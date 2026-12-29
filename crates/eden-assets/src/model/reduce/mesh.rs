//! The reducer's mesh and its collapse loop: vertices, faces and edges joined
//! by use records in circular lists, an error-ordered binary heap of edges,
//! and the half-edge collapse that runs until the cheapest edge costs too much.
//!
//! Everything here is order-exact to the client: list appends go to the tail, a
//! list walk starts at its head, a vertex's faces and edges are visited in
//! order of first appearance in its use list, a new edge joins the edge order
//! at its end, and the heap's sift rules (strict compares) decide ties. A
//! collapse removes the faces on the edge, moves every use of the removed
//! vertex to the kept one, and re-costs the kept vertex's edges.

use std::collections::HashMap;

use super::adjacency::Adjacency;
use super::{
    CALC_ERROR_FACTOR, EDGE_FLAG_A, EDGE_FLAG_B, EDGE_WEIGHT_A, EDGE_WEIGHT_B, Quadric,
    ReduceVertex, TexCloud, allow_collapse, store,
};

/// Edge flag that pins an edge at infinite cost (never set by the LOD build).
const EDGE_FLAG_PINNED: u8 = 0x01;

/// One vertex.
#[derive(Clone, Debug)]
struct Vertex {
    /// The summed texture cloud.
    tex: TexCloud,
    /// Its index in the geoset.
    index: u16,
    /// A seam vertex: never the vertex a collapse removes.
    locked: bool,
    /// Position.
    pos: [f32; 3],
    /// First texture coordinate.
    uv: [f32; 2],
    /// The summed error quadric.
    q: Quadric,
    /// The weld group it belongs to.
    group: Option<usize>,
    /// Head of its vertex-use list.
    uses: Option<usize>,
}

/// One end of one edge use.
#[derive(Clone, Copy, Debug)]
struct VertexUse {
    vertex: Option<usize>,
    edge_use: usize,
    next: usize,
    prev: usize,
    stamp: u32,
}

/// One face's use of one edge.
#[derive(Clone, Copy, Debug)]
struct EdgeUse {
    edge: Option<usize>,
    ends: [usize; 2],
    face_use: usize,
    next: usize,
    prev: usize,
    stamp: u32,
}

/// One triangle.
#[derive(Clone, Copy, Debug)]
struct FaceUse {
    face: Option<usize>,
    edges: [usize; 3],
    next: usize,
    prev: usize,
}

/// An undirected vertex pair.
#[derive(Clone, Copy, Debug)]
struct Edge {
    key: u32,
    uses: Option<usize>,
    heap: Option<usize>,
    err: f32,
    flags: u8,
    from: Option<usize>,
    stamp: u32,
}

/// An unordered vertex triple.
#[derive(Clone, Copy, Debug)]
struct Face {
    key: (u32, u32),
    uses: Option<usize>,
    stamp: u32,
}

/// Why a reduction stopped short.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReduceError {
    /// A record the mesh links to is missing (a malformed mesh).
    Broken,
}

type Res<T> = Result<T, ReduceError>;

/// The reducer's mesh.
#[derive(Debug, Default)]
pub struct Mesh {
    vertices: Vec<Vertex>,
    groups: Vec<Vec<u16>>,
    vertex_uses: Vec<VertexUse>,
    edge_uses: Vec<EdgeUse>,
    face_uses: Vec<FaceUse>,
    edges: Vec<Edge>,
    faces: Vec<Face>,
    edge_map: HashMap<u32, usize>,
    edge_order: Vec<usize>,
    face_map: HashMap<(u32, u32), usize>,
    heap: Vec<usize>,
    stamp: u32,
    has_uv: bool,
}

/// Looks one record up, a missing one being [`ReduceError::Broken`].
fn at<T>(v: &[T], i: usize) -> Res<&T> {
    v.get(i).ok_or(ReduceError::Broken)
}

/// As [`at`], mutable.
fn at_mut<T>(v: &mut [T], i: usize) -> Res<&mut T> {
    v.get_mut(i).ok_or(ReduceError::Broken)
}

/// The edge key: the larger index in the high half.
fn edge_key(a: u16, b: u16) -> u32 {
    let (a, b) = (u32::from(a), u32::from(b));
    if a < b { (a << 16) | b } else { (b << 16) | a }
}

/// The face key: `(high << 16 | low, middle << 8)` of the sorted indices.
fn face_key(a: u16, b: u16, c: u16) -> (u32, u32) {
    let mut s = [u32::from(a), u32::from(b), u32::from(c)];
    s.sort_unstable();
    let [lo, mid, hi] = s;
    ((hi << 16) | lo, mid << 8)
}

impl Mesh {
    /// Builds the mesh of `indices` over `vertices` (positions and first
    /// texture coordinates), with `adj` its adjacency, as the client's build
    /// does. `has_uv` says the geoset has texture coordinates.
    ///
    /// # Errors
    ///
    /// [`ReduceError::Broken`] when an index or group member is past the last
    /// vertex or `adj` does not match `indices`.
    pub fn build(
        vertices: &[ReduceVertex],
        indices: &[u16],
        adj: &Adjacency,
        has_uv: bool,
    ) -> Res<Self> {
        let mut m = Self {
            has_uv,
            ..Self::default()
        };
        for (i, v) in vertices.iter().enumerate() {
            m.vertices.push(Vertex {
                tex: TexCloud::default(),
                index: u16::try_from(i).map_err(|_| ReduceError::Broken)?,
                locked: false,
                pos: v.pos,
                uv: v.uv,
                q: Quadric::default(),
                group: None,
                uses: None,
            });
        }
        for (g, members) in adj.groups.iter().enumerate() {
            for &member in members {
                at_mut(&mut m.vertices, usize::from(member))?.group = Some(g);
            }
            m.groups.push(members.clone());
        }
        let tris = indices.as_chunks::<3>().0;
        let corners = tris.len().saturating_mul(3);
        if adj.by_vertex.len() != corners || adj.by_position.len() != corners {
            return Err(ReduceError::Broken);
        }
        for (t, tri) in tris.iter().enumerate() {
            m.add_triangle(t, tri.map(usize::from), adj)?;
        }
        if has_uv {
            for v in &mut m.vertices {
                v.tex = TexCloud::new(v.uv, v.q.area);
            }
        }
        m.add_edge_planes()?;
        m.merge_groups()?;
        Ok(m)
    }

    /// One triangle's edges, face, quadric and use records.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "the client's f32 quadric sums, op for op"
    )]
    fn add_triangle(&mut self, t: usize, [v0, v1, v2]: [usize; 3], adj: &Adjacency) -> Res<()> {
        let e = [
            self.lookup_edge(v0, v1)?,
            self.lookup_edge(v1, v2)?,
            self.lookup_edge(v2, v0)?,
        ];
        for (k, &edge) in e.iter().enumerate() {
            let slot = t.saturating_mul(3).saturating_add(k);
            let by_pos = *at(&adj.by_position, slot)?;
            let by_vertex = *at(&adj.by_vertex, slot)?;
            let edge = at_mut(&mut self.edges, edge)?;
            if by_pos == -1 {
                edge.flags |= EDGE_FLAG_A;
            }
            if by_vertex != by_pos {
                edge.flags |= EDGE_FLAG_B;
            }
        }
        let face = self.lookup_face(v0, v1, v2)?;
        let [p0, p1, p2] = [v0, v1, v2].map(|v| self.vertices.get(v).map(|x| x.pos));
        let (Some(p0), Some(p1), Some(p2)) = (p0, p1, p2) else {
            return Err(ReduceError::Broken);
        };
        let q = Quadric::from_face(p0, p1, p2);
        for v in [v0, v1, v2] {
            at_mut(&mut self.vertices, v)?.q += q;
        }
        let fu = self.face_uses.len();
        let eu0 = self.edge_uses.len();
        let vu0 = self.vertex_uses.len();
        for (k, (a, b)) in [(v0, v1), (v1, v2), (v2, v0)].into_iter().enumerate() {
            let eu = eu0.saturating_add(k);
            let va = vu0.saturating_add(k.saturating_mul(2));
            let vb = va.saturating_add(1);
            for (vu, v) in [(va, a), (vb, b)] {
                self.vertex_uses.push(VertexUse {
                    vertex: None,
                    edge_use: eu,
                    next: vu,
                    prev: vu,
                    stamp: 0,
                });
                self.append_vertex_use(v, vu)?;
            }
            let edge = *at(&e, k)?;
            self.edge_uses.push(EdgeUse {
                edge: None,
                ends: [va, vb],
                face_use: fu,
                next: eu,
                prev: eu,
                stamp: 0,
            });
            self.append_edge_use(edge, eu)?;
        }
        self.face_uses.push(FaceUse {
            face: None,
            edges: [eu0, eu0.saturating_add(1), eu0.saturating_add(2)],
            next: fu,
            prev: fu,
        });
        self.append_face_use(face, fu)
    }

    /// The edge-constraint planes, edge order, each flagged edge's uses in turn.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "the client's f32 quadric sums, op for op"
    )]
    fn add_edge_planes(&mut self) -> Res<()> {
        for e in self.edge_order.clone() {
            let edge = *at(&self.edges, e)?;
            if edge.flags & (EDGE_FLAG_A | EDGE_FLAG_B) == 0 {
                continue;
            }
            let Some(head) = edge.uses else { continue };
            let s = self.next_stamp();
            let mut eu = head;
            loop {
                let use_ = *at(&self.edge_uses, eu)?;
                let face = self.face_of_edge_use(eu)?;
                let corners = self.face_corners(face)?;
                let [a, b, c] = corners.map(|v| self.vertices.get(v).map(|x| x.pos));
                let (Some(a), Some(b), Some(c)) = (a, b, c) else {
                    return Err(ReduceError::Broken);
                };
                let p = self.vertex_of(at(&use_.ends, 0).copied()?)?;
                let q = self.vertex_of(at(&use_.ends, 1).copied()?)?;
                let (pp, qp) = (at(&self.vertices, p)?.pos, at(&self.vertices, q)?.pos);
                let quadric = Quadric::edge_constraint(
                    [a, b, c],
                    pp,
                    qp,
                    edge.flags,
                    (EDGE_WEIGHT_A, EDGE_WEIGHT_B),
                );
                at_mut(&mut self.vertices, p)?.q += quadric;
                at_mut(&mut self.vertices, q)?.q += quadric;
                at_mut(&mut self.edge_uses, eu)?.stamp = s;
                eu = use_.next;
                if at(&self.edge_uses, eu)?.stamp == s {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Each weld group's members all take the group's summed cloud and quadric.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "the client's f32 quadric and cloud sums, op for op"
    )]
    fn merge_groups(&mut self) -> Res<()> {
        for g in 0..self.groups.len() {
            let members = at(&self.groups, g)?.clone();
            let mut tex = TexCloud::default();
            let mut q = Quadric::default();
            for &member in &members {
                let v = at(&self.vertices, usize::from(member))?;
                let (vt, vq) = (v.tex, v.q);
                tex += vt;
                q += vq;
            }
            for &member in &members {
                let v = at_mut(&mut self.vertices, usize::from(member))?;
                v.tex = tex;
                v.q = q;
            }
        }
        Ok(())
    }

    /// Marks the seam vertices: a collapse never removes them.
    ///
    /// # Errors
    ///
    /// [`ReduceError::Broken`] when one is past the last vertex.
    pub fn lock(&mut self, seams: &[u16]) -> Res<()> {
        for &s in seams {
            at_mut(&mut self.vertices, usize::from(s))?.locked = true;
        }
        Ok(())
    }

    /// Collapses edges, cheapest first, while the cheapest costs less than `max`.
    ///
    /// # Errors
    ///
    /// [`ReduceError::Broken`] on a malformed mesh.
    pub fn optimize_error(&mut self, max: f32) -> Res<()> {
        for e in self.edge_order.clone() {
            self.calc_error(e)?;
            if at(&self.edges, e)?.heap.is_none() {
                self.enqueue(e)?;
            }
        }
        loop {
            let Some(&top) = self.heap.first() else {
                return Ok(());
            };
            if max <= at(&self.edges, top)?.err {
                return Ok(());
            }
            self.remove(0)?;
            if at(&self.edges, top)?.err == f32::INFINITY {
                return Ok(());
            }
            if !self.prepare(top)? {
                self.enqueue(top)?;
                continue;
            }
            let from = at(&self.edges, top)?.from.ok_or(ReduceError::Broken)?;
            let to = self.other_end(top, from)?;
            let mut it = SharedEdges::new(self, top)?;
            while let Some(e) = it.next(self)? {
                self.collapse_edge(e)?;
            }
            if let Some(g) = at(&self.vertices, from)?.group {
                for member in at(&self.groups, g)?.clone() {
                    let member = usize::from(member);
                    let target = self.closest(member, to)?;
                    self.replace(member, target)?;
                }
            }
        }
    }

    /// The surviving triangles, in creation order, as vertex indices.
    ///
    /// # Errors
    ///
    /// [`ReduceError::Broken`] on a malformed mesh.
    pub fn indices(&self) -> Res<Vec<u16>> {
        let mut out = Vec::new();
        for fu in &self.face_uses {
            if fu.face.is_none() {
                continue;
            }
            for &eu in &fu.edges {
                let vu = *at(&at(&self.edge_uses, eu)?.ends, 0)?;
                out.push(at(&self.vertices, self.vertex_of(vu)?)?.index);
            }
        }
        Ok(out)
    }

    // ---- the cost ---------------------------------------------------------

    /// Costs edge `e`: the cheaper of the two directions, then the veto penalty.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "the client's f32 quadric and cloud sums, op for op"
    )]
    fn calc_error(&mut self, e: usize) -> Res<()> {
        let edge = *at(&self.edges, e)?;
        if edge.flags & EDGE_FLAG_PINNED != 0 {
            return self.set_err(e, f32::INFINITY);
        }
        let head = edge.uses.ok_or(ReduceError::Broken)?;
        let ends = at(&self.edge_uses, head)?.ends;
        let v1 = self.vertex_of(ends[0])?;
        let v2 = self.vertex_of(ends[1])?;
        let (a, b) = (
            at(&self.vertices, v1)?.clone(),
            at(&self.vertices, v2)?.clone(),
        );
        let mut q = a.q;
        q += b.q;
        let mut tex = a.tex;
        tex += b.tex;
        let ea = if a.locked {
            f32::INFINITY
        } else {
            q.error(b.pos) * q.area
        };
        let eb = if b.locked {
            f32::INFINITY
        } else {
            q.error(a.pos) * q.area
        };
        let (ta, tb) = if self.has_uv {
            (tex.error(b.uv) * tex.weight, tex.weight * tex.error(a.uv))
        } else {
            (0.0, 0.0)
        };
        let den = f64::from(tex.weight) + f64::from(q.area);
        let cost_a = store((f64::from(ta) + f64::from(ea)) / den);
        let cost_b = store((f64::from(tb) + f64::from(eb)) / den);
        let (from, to) = if cost_a < cost_b {
            self.set_err(e, cost_a)?;
            (v1, v2)
        } else {
            self.set_err(e, cost_b)?;
            (v2, v1)
        };
        at_mut(&mut self.edges, e)?.from = Some(from);
        let penalty = at(&self.edges, e)?.err * CALC_ERROR_FACTOR;
        if !self.allow(from, to)? {
            self.set_err(e, penalty)?;
        }
        if let Some(g) = at(&self.vertices, from)?.group {
            for member in at(&self.groups, g)?.clone() {
                if !self.allow(usize::from(member), to)? {
                    self.set_err(e, penalty)?;
                }
            }
        }
        Ok(())
    }

    /// The collapse veto over the faces around `from`, in first-use order.
    fn allow(&mut self, from: usize, to: usize) -> Res<bool> {
        let s = self.next_stamp();
        let mut faces: Vec<[u32; 3]> = Vec::new();
        if let Some(head) = at(&self.vertices, from)?.uses {
            let mut vu = head;
            loop {
                let face = self.face_of_vertex_use(vu)?;
                let corners = self.face_corners(face)?;
                faces.push(corners.map(|c| u32::try_from(c).unwrap_or(u32::MAX)));
                at_mut(&mut self.vertex_uses, vu)?.stamp = s;
                at_mut(&mut self.faces, face)?.stamp = s;
                let mut done = false;
                while at(&self.faces, self.face_of_vertex_use(vu)?)?.stamp == s {
                    vu = at(&self.vertex_uses, vu)?.next;
                    if at(&self.vertex_uses, vu)?.stamp == s {
                        done = true;
                        break;
                    }
                }
                if done {
                    break;
                }
            }
        }
        let vertices = &self.vertices;
        let resolve = |i: u32| {
            let v = vertices.get(usize::try_from(i).ok()?)?;
            Some(ReduceVertex {
                pos: v.pos,
                uv: v.uv,
            })
        };
        let (from, to) = (
            u32::try_from(from).map_err(|_| ReduceError::Broken)?,
            u32::try_from(to).map_err(|_| ReduceError::Broken)?,
        );
        Ok(allow_collapse(resolve, &faces, from, to, self.has_uv))
    }

    /// Sets an edge's cost, re-placing it in the heap when queued.
    #[allow(
        clippy::float_cmp,
        reason = "the client skips an unchanged cost by exact compare"
    )]
    fn set_err(&mut self, e: usize, err: f32) -> Res<()> {
        let edge = at_mut(&mut self.edges, e)?;
        if edge.err == err {
            return Ok(());
        }
        edge.err = err;
        if let Some(i) = edge.heap {
            self.remove(i)?;
            self.enqueue(e)?;
        }
        Ok(())
    }

    /// Whether `e` may collapse now: false (and `e` raised) when a weld copy of
    /// it costs more.
    fn prepare(&mut self, e: usize) -> Res<bool> {
        let mut it = SharedEdges::new(self, e)?;
        while let Some(other) = it.next(self)? {
            let higher = at(&self.edges, other)?.err;
            if at(&self.edges, e)?.err < higher {
                self.set_err(e, higher)?;
                return Ok(false);
            }
        }
        Ok(true)
    }

    // ---- the collapse -----------------------------------------------------

    /// Removes the faces on edge `e`, then folds its `from` vertex onto the other end.
    fn collapse_edge(&mut self, e: usize) -> Res<()> {
        let from = at(&self.edges, e)?.from.ok_or(ReduceError::Broken)?;
        let to = self.other_end(e, from)?;
        if at(&self.vertices, from)?.locked {
            return Err(ReduceError::Broken);
        }
        let s = self.next_stamp();
        let mut cur = at(&self.edges, e)?.uses;
        while let Some(eu) = cur {
            at_mut(&mut self.edge_uses, eu)?.stamp = s;
            let use_ = *at(&self.edge_uses, eu)?;
            let fu = *at(&self.face_uses, use_.face_use)?;
            cur = (at(&self.edge_uses, use_.next)?.stamp != s).then_some(use_.next);
            for edge_use in fu.edges {
                self.drop_edge_use(edge_use)?;
            }
            self.unlink_face_use(use_.face_use)?;
        }
        self.replace(from, to)
    }

    /// Moves every use of `from` onto `to`, merges `from` into `to`, re-costs `to`'s edges.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "the client's f32 quadric and cloud sums, op for op"
    )]
    fn replace(&mut self, from: usize, to: usize) -> Res<()> {
        let s = self.next_stamp();
        let mut moved = Vec::new();
        if let Some(head) = at(&self.vertices, from)?.uses {
            let mut vu = head;
            loop {
                at_mut(&mut self.vertex_uses, vu)?.stamp = s;
                moved.push(vu);
                vu = at(&self.vertex_uses, vu)?.next;
                if at(&self.vertex_uses, vu)?.stamp == s {
                    break;
                }
            }
        }
        for vu in moved {
            self.replace_vertex_use(vu, to)?;
        }
        let f = at(&self.vertices, from)?.clone();
        let t = at_mut(&mut self.vertices, to)?;
        t.q += f.q;
        t.tex += f.tex;
        let s = self.next_stamp();
        let mut edges = Vec::new();
        if let Some(head) = at(&self.vertices, to)?.uses {
            let mut vu = head;
            'walk: loop {
                let e = self.edge_of_vertex_use(vu)?;
                edges.push(e);
                at_mut(&mut self.vertex_uses, vu)?.stamp = s;
                at_mut(&mut self.edges, e)?.stamp = s;
                while at(&self.edges, self.edge_of_vertex_use(vu)?)?.stamp == s {
                    vu = at(&self.vertex_uses, vu)?.next;
                    if at(&self.vertex_uses, vu)?.stamp == s {
                        break 'walk;
                    }
                }
            }
        }
        for e in edges {
            self.calc_error(e)?;
            if at(&self.edges, e)?.heap.is_none() {
                self.enqueue(e)?;
            }
        }
        Ok(())
    }

    /// Moves one vertex use onto `to`, re-homing its edge use and face use.
    fn replace_vertex_use(&mut self, vu: usize, to: usize) -> Res<()> {
        self.unlink_vertex_use(vu)?;
        self.append_vertex_use(to, vu)?;
        let eu = at(&self.vertex_uses, vu)?.edge_use;
        let use_ = *at(&self.edge_uses, eu)?;
        let a = self.vertex_of(use_.ends[0])?;
        let other = if a == to {
            self.vertex_of(use_.ends[1])?
        } else {
            a
        };
        let edge = self.lookup_edge(to, other)?;
        if use_.edge != Some(edge) {
            self.unlink_edge_use(eu)?;
            self.append_edge_use(edge, eu)?;
        }
        let fu = use_.face_use;
        let edges = at(&self.face_uses, fu)?.edges;
        let mut c = [0usize; 3];
        for (slot, edge_use) in c.iter_mut().zip(edges) {
            *slot = self.vertex_of(at(&self.edge_uses, edge_use)?.ends[0])?;
        }
        let (p, q) = if c[0] == to {
            (c[1], c[2])
        } else if c[1] != to {
            (c[0], c[1])
        } else {
            (c[0], c[2])
        };
        let face = self.lookup_face(to, p, q)?;
        if at(&self.face_uses, fu)?.face != Some(face) {
            self.unlink_face_use(fu)?;
            self.append_face_use(face, fu)?;
        }
        Ok(())
    }

    /// The copy of `to` (itself or a weld-group member) whose texture
    /// coordinate is nearest `v`'s; `to` unless one is strictly nearer.
    fn closest(&self, v: usize, to: usize) -> Res<usize> {
        let Some(g) = at(&self.vertices, to)?.group else {
            return Ok(to);
        };
        let mut best = to;
        let mut d = self.uv_distance(v, to)?;
        for &member in at(&self.groups, g)? {
            let member = usize::from(member);
            if member != to {
                let dm = self.uv_distance(v, member)?;
                if dm < d {
                    d = dm;
                    best = member;
                }
            }
        }
        Ok(best)
    }

    /// The stored squared texture distance, `0` without texture coordinates.
    fn uv_distance(&self, a: usize, b: usize) -> Res<f32> {
        if !self.has_uv {
            return Ok(0.0);
        }
        let (ua, ub) = (at(&self.vertices, a)?.uv, at(&self.vertices, b)?.uv);
        let [du, dv] = [ua[0] - ub[0], ua[1] - ub[1]].map(f64::from);
        Ok(store(du * du + dv * dv))
    }

    // ---- lookups ----------------------------------------------------------

    /// The edge between two vertices, made (at the end of the edge order) when new.
    fn lookup_edge(&mut self, a: usize, b: usize) -> Res<usize> {
        let key = edge_key(at(&self.vertices, a)?.index, at(&self.vertices, b)?.index);
        if let Some(&e) = self.edge_map.get(&key) {
            return Ok(e);
        }
        let e = self.edges.len();
        self.edges.push(Edge {
            key,
            uses: None,
            heap: None,
            err: 0.0,
            flags: 0,
            from: None,
            stamp: 0,
        });
        self.edge_map.insert(key, e);
        self.edge_order.push(e);
        Ok(e)
    }

    /// The face of three vertices in any order, made when new.
    fn lookup_face(&mut self, a: usize, b: usize, c: usize) -> Res<usize> {
        let [ia, ib, ic] = [a, b, c].map(|v| self.vertices.get(v).map(|x| x.index));
        let (Some(ia), Some(ib), Some(ic)) = (ia, ib, ic) else {
            return Err(ReduceError::Broken);
        };
        let key = face_key(ia, ib, ic);
        if let Some(&f) = self.face_map.get(&key) {
            return Ok(f);
        }
        let f = self.faces.len();
        self.faces.push(Face {
            key,
            uses: None,
            stamp: 0,
        });
        self.face_map.insert(key, f);
        Ok(f)
    }

    fn vertex_of(&self, vu: usize) -> Res<usize> {
        at(&self.vertex_uses, vu)?.vertex.ok_or(ReduceError::Broken)
    }

    fn edge_of_vertex_use(&self, vu: usize) -> Res<usize> {
        let eu = at(&self.vertex_uses, vu)?.edge_use;
        at(&self.edge_uses, eu)?.edge.ok_or(ReduceError::Broken)
    }

    fn face_of_edge_use(&self, eu: usize) -> Res<usize> {
        let fu = at(&self.edge_uses, eu)?.face_use;
        at(&self.face_uses, fu)?.face.ok_or(ReduceError::Broken)
    }

    fn face_of_vertex_use(&self, vu: usize) -> Res<usize> {
        self.face_of_edge_use(at(&self.vertex_uses, vu)?.edge_use)
    }

    /// A face's corners: its first face use's edge uses' start vertices.
    fn face_corners(&self, face: usize) -> Res<[usize; 3]> {
        let fu = at(&self.faces, face)?.uses.ok_or(ReduceError::Broken)?;
        let edges = at(&self.face_uses, fu)?.edges;
        let mut out = [0usize; 3];
        for (slot, eu) in out.iter_mut().zip(edges) {
            *slot = self.vertex_of(at(&self.edge_uses, eu)?.ends[0])?;
        }
        Ok(out)
    }

    /// The end of `e` (by its first use) that is not `v`.
    fn other_end(&self, e: usize, v: usize) -> Res<usize> {
        let head = at(&self.edges, e)?.uses.ok_or(ReduceError::Broken)?;
        let ends = at(&self.edge_uses, head)?.ends;
        let a = self.vertex_of(ends[0])?;
        let b = self.vertex_of(ends[1])?;
        if a != v && b != v {
            return Err(ReduceError::Broken);
        }
        Ok(if a == v { b } else { a })
    }

    fn next_stamp(&mut self) -> u32 {
        self.stamp = self.stamp.wrapping_add(1);
        self.stamp
    }

    // ---- the lists --------------------------------------------------------

    fn append_vertex_use(&mut self, v: usize, vu: usize) -> Res<()> {
        let head = at(&self.vertices, v)?.uses;
        let (next, prev) = match head {
            None => {
                at_mut(&mut self.vertices, v)?.uses = Some(vu);
                (vu, vu)
            }
            Some(h) => {
                let tail = at(&self.vertex_uses, h)?.prev;
                at_mut(&mut self.vertex_uses, tail)?.next = vu;
                at_mut(&mut self.vertex_uses, h)?.prev = vu;
                (h, tail)
            }
        };
        let u = at_mut(&mut self.vertex_uses, vu)?;
        u.next = next;
        u.prev = prev;
        u.vertex = Some(v);
        Ok(())
    }

    fn unlink_vertex_use(&mut self, vu: usize) -> Res<()> {
        let u = *at(&self.vertex_uses, vu)?;
        let v = u.vertex.ok_or(ReduceError::Broken)?;
        if u.next == vu {
            at_mut(&mut self.vertices, v)?.uses = None;
        } else {
            let vertex = at_mut(&mut self.vertices, v)?;
            if vertex.uses == Some(vu) {
                vertex.uses = Some(u.next);
            }
            at_mut(&mut self.vertex_uses, u.prev)?.next = u.next;
            at_mut(&mut self.vertex_uses, u.next)?.prev = u.prev;
        }
        let u = at_mut(&mut self.vertex_uses, vu)?;
        u.vertex = None;
        Ok(())
    }

    fn append_edge_use(&mut self, e: usize, eu: usize) -> Res<()> {
        let head = at(&self.edges, e)?.uses;
        let (next, prev) = match head {
            None => {
                at_mut(&mut self.edges, e)?.uses = Some(eu);
                (eu, eu)
            }
            Some(h) => {
                let tail = at(&self.edge_uses, h)?.prev;
                at_mut(&mut self.edge_uses, tail)?.next = eu;
                at_mut(&mut self.edge_uses, h)?.prev = eu;
                (h, tail)
            }
        };
        let u = at_mut(&mut self.edge_uses, eu)?;
        u.next = next;
        u.prev = prev;
        u.edge = Some(e);
        Ok(())
    }

    /// Unlinks an edge use from its edge; an edge left with none is removed
    /// from the lookup and the heap.
    fn unlink_edge_use(&mut self, eu: usize) -> Res<()> {
        let u = *at(&self.edge_uses, eu)?;
        let e = u.edge.ok_or(ReduceError::Broken)?;
        if u.next == eu {
            let edge = at_mut(&mut self.edges, e)?;
            edge.uses = None;
            let (key, heap) = (edge.key, edge.heap);
            self.edge_map.remove(&key);
            if let Some(i) = heap {
                self.remove(i)?;
            }
        } else {
            let edge = at_mut(&mut self.edges, e)?;
            if edge.uses == Some(eu) {
                edge.uses = Some(u.next);
            }
            at_mut(&mut self.edge_uses, u.prev)?.next = u.next;
            at_mut(&mut self.edge_uses, u.next)?.prev = u.prev;
        }
        at_mut(&mut self.edge_uses, eu)?.edge = None;
        Ok(())
    }

    /// Unlinks both ends of an edge use from their vertices, then the use from its edge.
    fn drop_edge_use(&mut self, eu: usize) -> Res<()> {
        let ends = at(&self.edge_uses, eu)?.ends;
        for vu in ends {
            self.unlink_vertex_use(vu)?;
        }
        self.unlink_edge_use(eu)
    }

    fn append_face_use(&mut self, f: usize, fu: usize) -> Res<()> {
        let head = at(&self.faces, f)?.uses;
        let (next, prev) = match head {
            None => {
                at_mut(&mut self.faces, f)?.uses = Some(fu);
                (fu, fu)
            }
            Some(h) => {
                let tail = at(&self.face_uses, h)?.prev;
                at_mut(&mut self.face_uses, tail)?.next = fu;
                at_mut(&mut self.face_uses, h)?.prev = fu;
                (h, tail)
            }
        };
        let u = at_mut(&mut self.face_uses, fu)?;
        u.next = next;
        u.prev = prev;
        u.face = Some(f);
        Ok(())
    }

    /// Unlinks a face use from its face; a face left with none is removed from the lookup.
    fn unlink_face_use(&mut self, fu: usize) -> Res<()> {
        let u = *at(&self.face_uses, fu)?;
        let f = u.face.ok_or(ReduceError::Broken)?;
        if u.next == fu {
            let face = at_mut(&mut self.faces, f)?;
            face.uses = None;
            let key = face.key;
            self.face_map.remove(&key);
        } else {
            let face = at_mut(&mut self.faces, f)?;
            if face.uses == Some(fu) {
                face.uses = Some(u.next);
            }
            at_mut(&mut self.face_uses, u.prev)?.next = u.next;
            at_mut(&mut self.face_uses, u.next)?.prev = u.prev;
        }
        at_mut(&mut self.face_uses, fu)?.face = None;
        Ok(())
    }

    // ---- the heap ---------------------------------------------------------

    fn key(&self, slot: usize) -> Res<f32> {
        Ok(at(&self.edges, *at(&self.heap, slot)?)?.err)
    }

    fn place(&mut self, slot: usize, e: usize) -> Res<()> {
        *at_mut(&mut self.heap, slot)? = e;
        at_mut(&mut self.edges, e)?.heap = Some(slot);
        Ok(())
    }

    /// Adds `e`, sifting up past every parent that costs more.
    fn enqueue(&mut self, e: usize) -> Res<()> {
        let err = at(&self.edges, e)?.err;
        let mut k = self.heap.len();
        self.heap.push(e);
        while k != 0 {
            let p = k.saturating_sub(1) >> 1;
            if self.key(p)? <= err {
                break;
            }
            let parent = *at(&self.heap, p)?;
            self.place(k, parent)?;
            k = p;
        }
        self.place(k, e)
    }

    /// Removes the edge in heap slot `i`: the last edge refills the slot,
    /// sifting up past dearer parents (then the parent that came down sifts
    /// down instead), else sifting down while not cheaper than the cheaper child.
    fn remove(&mut self, i: usize) -> Res<()> {
        let removed = *at(&self.heap, i)?;
        at_mut(&mut self.edges, removed)?.heap = None;
        let last = self.heap.pop().ok_or(ReduceError::Broken)?;
        let n = self.heap.len();
        if n == i {
            return Ok(());
        }
        let mut elem = last;
        let elem_err = |m: &Self, x: usize| m.edges.get(x).map(|e| e.err);
        if i != 0 {
            let mut p = i.saturating_sub(1) >> 1;
            let last_err = elem_err(self, last).ok_or(ReduceError::Broken)?;
            if last_err < self.key(p)? {
                let mut k = i;
                let mut top;
                loop {
                    top = p;
                    let parent = *at(&self.heap, top)?;
                    self.place(k, parent)?;
                    if top == 0 {
                        break;
                    }
                    p = top.saturating_sub(1) >> 1;
                    k = top;
                    // The client's strict compare: a NaN key stops the sift.
                    if last_err.partial_cmp(&self.key(p)?) != Some(std::cmp::Ordering::Less) {
                        break;
                    }
                }
                self.place(top, last)?;
                elem = *at(&self.heap, i)?;
            }
        }
        let err = elem_err(self, elem).ok_or(ReduceError::Broken)?;
        let mut k = i;
        loop {
            let mut c = k.saturating_mul(2).saturating_add(1);
            if c >= n {
                break;
            }
            let d = c.saturating_add(1);
            if d < n && self.key(d)? < self.key(c)? {
                c = d;
            }
            if err < self.key(c)? {
                break;
            }
            let child = *at(&self.heap, c)?;
            self.place(k, child)?;
            k = c;
        }
        self.place(k, elem)
    }
}

/// The edges between two weld groups: the edge itself when neither end is
/// welded, else every edge between a member of the first end's group and a
/// member of the second's, setting each one's `from` to the member on the
/// side the edge's own `from` is on.
struct SharedEdges {
    single: Option<usize>,
    ends: [usize; 2],
    counts: [usize; 2],
    i: usize,
    j: usize,
    from_first: bool,
}

impl SharedEdges {
    fn new(m: &Mesh, e: usize) -> Res<Self> {
        let edge = at(&m.edges, e)?;
        let head = edge.uses.ok_or(ReduceError::Broken)?;
        let ends = at(&m.edge_uses, head)?.ends;
        let a = m.vertex_of(ends[0])?;
        let b = m.vertex_of(ends[1])?;
        let count = |v: usize| -> Res<usize> {
            Ok(match at(&m.vertices, v)?.group {
                Some(g) => at(&m.groups, g)?.len(),
                None => 1,
            })
        };
        let grouped = at(&m.vertices, a)?.group.is_some() || at(&m.vertices, b)?.group.is_some();
        Ok(Self {
            single: (!grouped).then_some(e),
            ends: [a, b],
            counts: [count(a)?, count(b)?],
            i: 0,
            j: 0,
            from_first: edge.from == Some(a),
        })
    }

    /// Member `k` of vertex `v`'s group (`v` itself when ungrouped).
    fn member(m: &Mesh, v: usize, k: usize) -> Res<usize> {
        match at(&m.vertices, v)?.group {
            Some(g) => Ok(usize::from(*at(at(&m.groups, g)?, k)?)),
            None => Ok(v),
        }
    }

    fn next(&mut self, m: &mut Mesh) -> Res<Option<usize>> {
        if let Some(e) = self.single.take() {
            self.i = usize::MAX;
            return Ok(Some(e));
        }
        while self.i < self.counts[0] {
            let v0 = Self::member(m, self.ends[0], self.i)?;
            while self.j < self.counts[1] {
                let v1 = Self::member(m, self.ends[1], self.j)?;
                let key = edge_key(at(&m.vertices, v0)?.index, at(&m.vertices, v1)?.index);
                self.j = self.j.saturating_add(1);
                if let Some(&e) = m.edge_map.get(&key) {
                    if self.j == self.counts[1] {
                        self.i = self.i.saturating_add(1);
                        self.j = 0;
                    }
                    let from = if self.from_first { v0 } else { v1 };
                    at_mut(&mut m.edges, e)?.from = Some(from);
                    let (a, b) = {
                        let head = at(&m.edges, e)?.uses.ok_or(ReduceError::Broken)?;
                        let ends = at(&m.edge_uses, head)?.ends;
                        (m.vertex_of(ends[0])?, m.vertex_of(ends[1])?)
                    };
                    if from != a && from != b {
                        return Err(ReduceError::Broken);
                    }
                    return Ok(Some(e));
                }
            }
            self.i = self.i.saturating_add(1);
            self.j = 0;
        }
        Ok(None)
    }
}
