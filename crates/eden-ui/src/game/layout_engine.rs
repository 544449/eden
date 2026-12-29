//! The layout engine of windows built in code.
//!
//! A window built in code fills one [`ControlLayout`] once and re-runs
//! [`ControlLayout::size`] over the same tree on every resize or rescale;
//! [`ControlLayout::size_query`] answers the native-size query. The tree is rebuilt
//! only when the window's content changes ([`ControlLayout::clear`] then build
//! again).
//!
//! | Part | Here |
//! |---|---|
//! | rows, columns, children and gaps | [`ControlLayout::row`] … [`ControlLayout::end`] |
//! | a node's dimensions, margins and hidden size | [`SizeNode::set_dims`] … |
//! | placing the children | [`ControlLayout::size`] |
//! | the natural size | [`ControlLayout::size_query`] |
//! | a window placing, measuring and trimming by hand | [`FrameMargins`] |
//! | which children are shown and their native sizes | [`LayoutFrames`] |
//!
//! The engine runs in the client's y-up space; [`Rect`] in and out is y-down
//! (top-left origin), relative to the same space as the content rect.

use std::collections::BTreeMap;
use std::fmt;

use super::scale::{Rect, Unit};

/// Margin flags.
pub mod flags {
    /// Aligned to / trimmed from the bottom edge.
    pub const BOTTOM: u32 = 0x1;
    /// Centred; both axes share the bit.
    pub const CENTER: u32 = 0x2;
    /// Aligned to / trimmed from the left edge.
    pub const LEFT: u32 = 0x4;
    /// Aligned to / trimmed from the right edge.
    pub const RIGHT: u32 = 0x8;
    /// Aligned to / trimmed from the top edge.
    pub const TOP: u32 = 0x10;
    /// Takes the whole width.
    pub const FILL_H: u32 = 0x20;
    /// Takes the whole height.
    pub const FILL_V: u32 = 0x40;
    /// Consumes its width from a `Row`'s remaining space.
    pub const STACK_H: u32 = 0x80;
    /// Consumes its height from a `Column`'s remaining space.
    pub const STACK_V: u32 = 0x100;
    /// The horizontal bits of the margin flags.
    pub const HORIZONTAL_MASK: u32 = CENTER | LEFT | RIGHT | FILL_H;
    /// The vertical bits.
    pub const VERTICAL_MASK: u32 = BOTTOM | CENTER | TOP | FILL_V;
    /// Both stack bits.
    pub const STACK: u32 = STACK_H | STACK_V;
}

use flags::{
    BOTTOM, CENTER, FILL_H, FILL_V, HORIZONTAL_MASK, LEFT, RIGHT, STACK, STACK_H, STACK_V, TOP,
    VERTICAL_MASK,
};

/// The dimension bits.
const DIMS_MAX: u8 = 0x1;
const DIMS_MIN: u8 = 0x2;
const DIMS_EXACT: u8 = 0x4;
const DIMS_FRACTION: u8 = 0x8;
const DIMS_SIZE_HIDDEN: u8 = 0x10;

/// Setting dimensions turns a zero MAX component into this.
const UNBOUNDED: Unit = 100_000.0;

/// The horizontal layout mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutH {
    /// [`flags::LEFT`].
    Left,
    /// [`flags::CENTER`].
    Center,
    /// [`flags::RIGHT`].
    Right,
    /// [`flags::FILL_H`].
    Fill,
}

/// The vertical layout mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutV {
    /// [`flags::TOP`].
    Top,
    /// [`flags::CENTER`].
    Center,
    /// [`flags::BOTTOM`].
    Bottom,
    /// [`flags::FILL_V`].
    Fill,
}

/// The flags the layout builds from its enums: `stack`
/// adds [`flags::STACK_H`] unless `h` is centred and [`flags::STACK_V`] unless
/// `v` is.
pub const fn margin_flags(h: LayoutH, v: LayoutV, stack: bool) -> u32 {
    let hf = match h {
        LayoutH::Left => LEFT,
        LayoutH::Center => CENTER,
        LayoutH::Right => RIGHT,
        LayoutH::Fill => FILL_H,
    };
    let vf = match v {
        LayoutV::Top => TOP,
        LayoutV::Center => CENTER,
        LayoutV::Bottom => BOTTOM,
        LayoutV::Fill => FILL_V,
    };
    let mut f = hf | vf;
    if stack {
        if !matches!(h, LayoutH::Center) {
            f |= STACK_H;
        }
        if !matches!(v, LayoutV::Center) {
            f |= STACK_V;
        }
    }
    f
}

/// The size mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DimsType {
    /// An upper bound; a `0` component is unbounded.
    Max,
    /// A lower bound per non-zero component.
    Min,
    /// The size per non-zero component.
    Exact,
    /// `dims × available`, then exact.
    Fraction,
}

/// A node's margins, in y-up order.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Margins {
    /// `x0`.
    pub left: Unit,
    /// `y0` (y-up).
    pub bottom: Unit,
    /// `x1`.
    pub right: Unit,
    /// `y1` (y-up).
    pub top: Unit,
}

impl Margins {
    /// The same margin on every edge.
    pub const fn all(m: Unit) -> Self {
        Self {
            left: m,
            bottom: m,
            right: m,
            top: m,
        }
    }
}

/// A node's type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NodeKind {
    /// Children stack vertically.
    Column,
    /// The window's child with this id.
    Child(u32),
    /// A fixed amount trimmed from the named edge.
    Gap(Unit),
    /// Children stack horizontally.
    Row,
}

/// One node of a layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeNode {
    kind: NodeKind,
    flags: u32,
    dims: [Unit; 2],
    dims_bits: u8,
    margins: Margins,
}

impl SizeNode {
    fn new(kind: NodeKind, flags: u32) -> Self {
        Self {
            kind,
            flags,
            dims: [UNBOUNDED; 2],
            dims_bits: DIMS_MAX,
            margins: Margins::default(),
        }
    }

    /// Sets the dimensions.
    pub fn set_dims(&mut self, dims: [Unit; 2], ty: DimsType) -> &mut Self {
        let hidden = self.dims_bits & DIMS_SIZE_HIDDEN;
        let (dims, bits) = match ty {
            DimsType::Max => (dims.map(|d| if d == 0.0 { UNBOUNDED } else { d }), DIMS_MAX),
            DimsType::Min => (dims, DIMS_MIN),
            DimsType::Exact => (dims, DIMS_EXACT),
            DimsType::Fraction => (dims, DIMS_EXACT | DIMS_FRACTION),
        };
        self.dims = dims;
        self.dims_bits = hidden | bits;
        self
    }

    /// Sets the margins.
    pub fn set_margins(&mut self, margins: Margins) -> &mut Self {
        self.margins = margins;
        self
    }

    /// Hidden size: a hidden child still takes its space.
    pub fn size_hidden(&mut self, on: bool) -> &mut Self {
        if on {
            self.dims_bits |= DIMS_SIZE_HIDDEN;
        } else {
            self.dims_bits &= !DIMS_SIZE_HIDDEN;
        }
        self
    }

    /// The node's type.
    pub fn kind(&self) -> NodeKind {
        self.kind
    }

    /// The margin flags ([`flags`]).
    pub fn flags(&self) -> u32 {
        self.flags
    }
}

/// What the layout asks of the window's children.
pub trait LayoutFrames {
    /// Whether child `id` is shown; `None` when there is no such child.
    fn shown(&self, id: u32) -> Option<bool>;
    /// Child `id`'s native size in `avail`.
    fn native_size(&self, id: u32, avail: [Unit; 2]) -> [Unit; 2];
}

/// Children with fixed native sizes (the size ignores `avail`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FixedFrames {
    children: BTreeMap<u32, ([Unit; 2], bool)>,
}

impl FixedFrames {
    /// No children.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds (or replaces) a shown child.
    #[must_use]
    pub fn with(mut self, id: u32, size: [Unit; 2]) -> Self {
        self.children.insert(id, (size, true));
        self
    }

    /// Shows or hides an existing child.
    pub fn set_shown(&mut self, id: u32, shown: bool) {
        if let Some(c) = self.children.get_mut(&id) {
            c.1 = shown;
        }
    }
}

impl LayoutFrames for FixedFrames {
    fn shown(&self, id: u32) -> Option<bool> {
        self.children.get(&id).map(|c| c.1)
    }

    fn native_size(&self, id: u32, _avail: [Unit; 2]) -> [Unit; 2] {
        self.children.get(&id).map_or([0.0; 2], |c| c.0)
    }
}

/// One child placed by [`ControlLayout::size`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The child id.
    pub id: u32,
    /// Its rect, y-down, in the content rect's space.
    pub rect: Rect,
}

/// A tree the layout refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutError {
    /// Node 0 is not a `Row` or `Column`.
    RootNotContainer,
    /// A `Row`/`Column` has no `End`.
    Unterminated,
    /// The walk from the root ends before the last entry, or the last entry is
    /// not an `End`.
    Trailing {
        /// Where the walk ended.
        index: usize,
    },
    /// A gap with a fill flag.
    GapFill {
        /// The node.
        index: usize,
    },
    /// A gap with exact dims.
    GapExact {
        /// The node.
        index: usize,
    },
    /// Negative fraction dims.
    NegativeFraction {
        /// The node.
        index: usize,
    },
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RootNotContainer => write!(f, "layout node 0 is not a row or column"),
            Self::Unterminated => write!(f, "layout row/column has no end"),
            Self::Trailing { index } => {
                write!(f, "layout walk ends at node {index}, not the last end")
            }
            Self::GapFill { index } => write!(f, "layout gap {index} has a fill flag"),
            Self::GapExact { index } => write!(f, "layout gap {index} has exact dims"),
            Self::NegativeFraction { index } => {
                write!(f, "layout node {index} has negative fraction dims")
            }
        }
    }
}

impl std::error::Error for LayoutError {}

/// A code layout: a flat preorder list of nodes, `None` = `End`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ControlLayout {
    nodes: Vec<Option<SizeNode>>,
}

impl ControlLayout {
    /// An empty layout.
    pub fn new() -> Self {
        Self::default()
    }

    /// Removes every node.
    pub fn clear(&mut self) {
        self.nodes.clear();
    }

    /// The entries, `None` = `End`.
    pub fn nodes(&self) -> &[Option<SizeNode>] {
        &self.nodes
    }

    fn push(&mut self, node: SizeNode) -> &mut SizeNode {
        self.nodes.push(Some(node));
        match self.nodes.last_mut() {
            Some(Some(n)) => n,
            _ => unreachable!("just pushed"),
        }
    }

    /// A row: children stack horizontally until [`Self::end`].
    pub fn row(&mut self, h: LayoutH, v: LayoutV, stack: bool) -> &mut SizeNode {
        self.push(SizeNode::new(NodeKind::Row, margin_flags(h, v, stack)))
    }

    /// A column: children stack vertically until [`Self::end`].
    pub fn column(&mut self, h: LayoutH, v: LayoutV, stack: bool) -> &mut SizeNode {
        self.push(SizeNode::new(NodeKind::Column, margin_flags(h, v, stack)))
    }

    /// The window's child `id`.
    pub fn child(&mut self, id: u32, h: LayoutH, v: LayoutV, stack: bool) -> &mut SizeNode {
        self.push(SizeNode::new(
            NodeKind::Child(id),
            margin_flags(h, v, stack),
        ))
    }

    /// A gap: it always stacks.
    pub fn gap(&mut self, size: Unit, h: LayoutH, v: LayoutV) -> &mut SizeNode {
        self.push(SizeNode::new(NodeKind::Gap(size), margin_flags(h, v, true)))
    }

    /// Closes the innermost `Row`/`Column`.
    pub fn end(&mut self) {
        self.nodes.push(None);
    }

    /// Checks the tree before [`Self::size`] and [`Self::size_query`]. The typed
    /// builders cannot produce a refused flag combination.
    ///
    /// # Errors
    ///
    /// The first [`LayoutError`] in tree order.
    pub fn validate(&self) -> Result<(), LayoutError> {
        if self.nodes.is_empty() {
            return Ok(());
        }
        if !matches!(
            self.node(0).map(|n| n.kind),
            Some(NodeKind::Row | NodeKind::Column)
        ) {
            return Err(LayoutError::RootNotContainer);
        }
        let end = self.check(0)?;
        if end.saturating_add(1) != self.nodes.len() {
            return Err(LayoutError::Trailing { index: end });
        }
        Ok(())
    }

    /// Walks node `i` like the sizing does; returns the index it ends on.
    fn check(&self, i: usize) -> Result<usize, LayoutError> {
        let Some(n) = self.node(i) else {
            return Err(LayoutError::Unterminated);
        };
        if n.dims_bits & DIMS_FRACTION != 0 && (n.dims[0] < 0.0 || n.dims[1] < 0.0) {
            return Err(LayoutError::NegativeFraction { index: i });
        }
        match n.kind {
            NodeKind::Row | NodeKind::Column => {
                let mut j = i.saturating_add(1);
                loop {
                    match self.nodes.get(j) {
                        None => return Err(LayoutError::Unterminated),
                        Some(None) => return Ok(j),
                        Some(Some(_)) => j = self.check(j)?.saturating_add(1),
                    }
                }
            }
            NodeKind::Gap(_) if n.flags & (FILL_H | FILL_V) != 0 => {
                Err(LayoutError::GapFill { index: i })
            }
            // A fraction may be of 0.
            NodeKind::Gap(_)
                if n.dims_bits & DIMS_EXACT != 0 && n.dims[0] != 0.0 && n.dims[1] != 0.0 =>
            {
                Err(LayoutError::GapExact { index: i })
            }
            NodeKind::Child(_) | NodeKind::Gap(_) => Ok(i),
        }
    }

    fn node(&self, i: usize) -> Option<&SizeNode> {
        self.nodes.get(i).and_then(Option::as_ref)
    }

    /// A child that is missing, or hidden and not size-hidden, takes no part.
    fn shown(n: &SizeNode, frames: &impl LayoutFrames) -> bool {
        match n.kind {
            NodeKind::Child(id) => match frames.shown(id) {
                None => false,
                Some(shown) => shown || n.dims_bits & DIMS_SIZE_HIDDEN != 0,
            },
            _ => true,
        }
    }

    /// Places every shown child inside `content`
    /// (y-down), in tree order. An empty layout places nothing.
    ///
    /// # Errors
    ///
    /// [`Self::validate`]'s.
    pub fn size(
        &self,
        content: Rect,
        frames: &impl LayoutFrames,
    ) -> Result<Vec<Placed>, LayoutError> {
        self.validate()?;
        let mut out = Vec::new();
        if self.nodes.is_empty() {
            return Ok(out);
        }
        // y-up with the origin at the content rect's bottom-left.
        let mut r = Rect4 {
            x0: content.x,
            y0: 0.0,
            x1: content.right(),
            y1: content.h,
        };
        let mut sizer = Sizer {
            layout: self,
            frames,
            out: &mut out,
        };
        sizer.size(&mut 0, &mut r, [content.w, content.h], STACK_V);
        for p in &mut out {
            p.rect.y = content.bottom() - (p.rect.y + p.rect.h);
        }
        Ok(out)
    }

    /// The natural size, margins included. A zero
    /// component of `avail` is unbounded; an empty layout answers `[0, 0]`.
    ///
    /// # Errors
    ///
    /// [`Self::validate`]'s.
    pub fn size_query(
        &self,
        avail: [Unit; 2],
        frames: &impl LayoutFrames,
    ) -> Result<[Unit; 2], LayoutError> {
        self.validate()?;
        if self.nodes.is_empty() {
            return Ok([0.0; 2]);
        }
        let avail = avail.map(|a| if a == 0.0 { UNBOUNDED } else { a });
        Ok(self.query(&mut 0, avail, STACK_V, frames))
    }

    /// One node's natural size. Leaves `i` on the last
    /// entry the node spans (its `End` for a `Row`/`Column`).
    fn query(
        &self,
        i: &mut usize,
        avail: [Unit; 2],
        parent_stack: u32,
        frames: &impl LayoutFrames,
    ) -> [Unit; 2] {
        let Some(node) = self.node(*i) else {
            return [0.0; 2];
        };
        let shown = Self::shown(node, frames);
        let margin = node.margin_sums();
        let dims = node.dims_for(avail);
        let [dx, dy] = dims;
        let mut space = avail;
        if node.dims_bits & DIMS_MAX != 0 {
            space = zip2(space, dims, Unit::min);
        }
        let mut exact = false;
        if node.dims_bits & DIMS_EXACT != 0 {
            if dx == 0.0 {
                if dy != 0.0 {
                    space[1] = dy;
                }
            } else if dy == 0.0 {
                space[0] = dx;
            } else {
                exact = true;
            }
        }
        let mut space = zip2(space, margin, |s, m| (s - m).max(0.0));
        let mut out = [0.0; 2];
        match node.kind {
            NodeKind::Row | NodeKind::Column => {
                let row = matches!(node.kind, NodeKind::Row);
                *i = i.saturating_add(1);
                while let Some(child) = self.node(*i) {
                    let got = self.query(i, space, node.child_stack(), frames);
                    let got = zip2(got, space, Unit::min);
                    if !exact {
                        if child.flags & STACK != 0 {
                            *axis(&mut out, row) += pick(got, row);
                            if child.dims_bits & DIMS_FRACTION == 0 {
                                *axis(&mut space, row) -= pick(got, row);
                            }
                        }
                        let across = axis(&mut out, !row);
                        *across = across.max(pick(got, !row));
                    }
                    *i = i.saturating_add(1);
                }
            }
            NodeKind::Child(id) => {
                if shown && !exact {
                    out = frames.native_size(id, space);
                }
            }
            NodeKind::Gap(size) => {
                let fl = fix_gap(node.flags & (parent_stack | !STACK));
                if fl & (LEFT | RIGHT) != 0 {
                    out[0] = size;
                } else if fl & (BOTTOM | TOP) != 0 {
                    out[1] = size;
                }
            }
        }
        if shown {
            out = zip2(out, dims, |o, d| {
                if d == 0.0 {
                    o
                } else if node.dims_bits & DIMS_EXACT != 0 {
                    d
                } else if node.dims_bits & DIMS_MIN != 0 {
                    o.max(d)
                } else {
                    o
                }
            });
            out = zip2(out, margin, |o, m| o + m);
        }
        // A node whose space is used up reports the whole extent.
        let used_up = space.map(|s| s == 0.0);
        let [ox, oy] = out;
        let [ax, ay] = avail;
        [
            if used_up[0] { ax } else { ox },
            if used_up[1] { ay } else { oy },
        ]
    }
}

/// `[f(a.x, b.x), f(a.y, b.y)]`.
fn zip2(a: [Unit; 2], b: [Unit; 2], f: impl Fn(Unit, Unit) -> Unit) -> [Unit; 2] {
    let ([ax, ay], [bx, by]) = (a, b);
    [f(ax, bx), f(ay, by)]
}

/// The x (`horizontal`) or y component.
fn axis(v: &mut [Unit; 2], horizontal: bool) -> &mut Unit {
    let [x, y] = v;
    if horizontal { x } else { y }
}

/// The x (`horizontal`) or y component.
fn pick(v: [Unit; 2], horizontal: bool) -> Unit {
    let [x, y] = v;
    if horizontal { x } else { y }
}

impl SizeNode {
    /// The dims, times `avail` for a fraction.
    fn dims_for(&self, avail: [Unit; 2]) -> [Unit; 2] {
        if self.dims_bits & DIMS_FRACTION != 0 {
            zip2(self.dims, avail, |d, a| d * a)
        } else {
            self.dims
        }
    }

    /// `[left + right, bottom + top]`.
    fn margin_sums(&self) -> [Unit; 2] {
        let m = self.margins;
        [m.left + m.right, m.bottom + m.top]
    }

    /// The stack bit a container passes its children.
    fn child_stack(&self) -> u32 {
        if matches!(self.kind, NodeKind::Row) {
            STACK_H
        } else {
            STACK_V
        }
    }
}

/// A gap's margin flags: a gap keeps only the axis it stacks along.
fn fix_gap(f: u32) -> u32 {
    let mut f = f;
    if f & STACK_H == 0 {
        f &= !HORIZONTAL_MASK;
    }
    if f & STACK_V == 0 {
        f &= !VERTICAL_MASK;
    }
    f
}

/// A rect as four edges, y-up: `y0` is the bottom edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect4 {
    x0: Unit,
    y0: Unit,
    x1: Unit,
    y1: Unit,
}

impl Rect4 {
    fn size(&self) -> [Unit; 2] {
        [self.x1 - self.x0, self.y1 - self.y0]
    }

    /// Moves each named edge in by `a`, never past the opposite edge.
    fn trim(&mut self, a: Unit, edges: u32) {
        if edges & BOTTOM != 0 {
            self.y0 = (self.y0 + a).min(self.y1);
        }
        if edges & LEFT != 0 {
            self.x0 = (self.x0 + a).min(self.x1);
        }
        if edges & RIGHT != 0 {
            self.x1 = (self.x1 - a).max(self.x0);
        }
        if edges & TOP != 0 {
            self.y1 = (self.y1 - a).max(self.y0);
        }
    }
}

/// One sizing pass.
struct Sizer<'a, F> {
    layout: &'a ControlLayout,
    frames: &'a F,
    out: &'a mut Vec<Placed>,
}

impl<F: LayoutFrames> Sizer<'_, F> {
    /// Places node `i` in `r` and leaves in `r` what remains for its siblings.
    fn size(&mut self, i: &mut usize, rect: &mut Rect4, avail: [Unit; 2], parent_stack: u32) {
        let Some(node) = self.layout.node(*i).copied() else {
            return;
        };
        if !ControlLayout::shown(&node, self.frames) {
            return;
        }
        let input = *rect;
        let mg = node.margins;
        let [margin_x, margin_y] = node.margin_sums();
        let dims = node.dims_for(avail);
        let mut avail = avail;
        if node.dims_bits & DIMS_MAX != 0 {
            avail = zip2(avail, dims, Unit::min);
        }
        let mut fl = if node.flags & !STACK == CENTER {
            CENTER
        } else {
            node.flags & (parent_stack | !STACK)
        };
        if fl & LEFT != 0 {
            rect.trim(mg.left, LEFT);
        } else if fl & RIGHT != 0 {
            rect.trim(mg.right, RIGHT);
        } else if fl & (CENTER | FILL_H) != 0 {
            rect.trim(mg.left, LEFT);
            rect.trim(mg.right, RIGHT);
        }
        if fl & BOTTOM != 0 {
            rect.trim(mg.bottom, BOTTOM);
        } else if fl & TOP != 0 {
            rect.trim(mg.top, TOP);
        } else if fl & (CENTER | FILL_V) != 0 {
            rect.trim(mg.bottom, BOTTOM);
            rect.trim(mg.top, TOP);
        }
        match node.kind {
            NodeKind::Row | NodeKind::Column => {
                let [qw, qh] =
                    self.layout
                        .query(&mut i.clone(), avail, node.child_stack(), self.frames);
                let size = [(qw - margin_x).max(0.0), (qh - margin_y).max(0.0)];
                self.size_container(i, &node, fl, rect, size);
            }
            NodeKind::Child(id) => {
                let exact = node.dims_bits & DIMS_EXACT != 0;
                let [dx, dy] = dims;
                let (bx, vx) = param(node.dims_bits, dx, exact && fl & FILL_H == 0, margin_x);
                let (by, vy) = param(node.dims_bits, dy, exact && fl & FILL_V == 0, margin_y);
                let params = Params {
                    x: bx,
                    y: by,
                    v: [vx, vy],
                };
                self.place_child(id, fl, rect, params);
            }
            NodeKind::Gap(size) => {
                fl = fix_gap(fl);
                rect.trim(size, fl);
            }
        }
        if fl & STACK_H != 0 {
            if fl & LEFT != 0 {
                rect.trim(mg.right, LEFT);
            } else if fl & RIGHT != 0 {
                rect.trim(mg.left, RIGHT);
            }
        } else if margin_x != 0.0 {
            rect.x0 = input.x0;
            rect.x1 = input.x1;
        }
        if fl & STACK_V != 0 {
            if fl & BOTTOM != 0 {
                rect.trim(mg.top, BOTTOM);
            } else if fl & TOP != 0 {
                rect.trim(mg.bottom, TOP);
            }
        } else if margin_y != 0.0 {
            rect.y0 = input.y0;
            rect.y1 = input.y1;
        }
    }

    /// A `Row`/`Column`: cuts the `[w, h]` cell from `rect`, places the
    /// children in it, then consumes the cell from `rect` along the parent's
    /// axis.
    fn size_container(
        &mut self,
        i: &mut usize,
        node: &SizeNode,
        fl: u32,
        rect: &mut Rect4,
        [w, h]: [Unit; 2],
    ) {
        let mut cell = *rect;
        if fl & BOTTOM != 0 {
            cell.y1 = h + rect.y0;
        } else if fl & TOP != 0 {
            cell.y0 = rect.y1 - h;
        } else if fl & VERTICAL_MASK == CENTER {
            let mid = Unit::midpoint(rect.y1, rect.y0);
            cell.y0 = mid - h * 0.5;
            cell.y1 = h * 0.5 + mid;
        }
        if fl & LEFT != 0 {
            cell.x1 = w + rect.x0;
        } else if fl & RIGHT != 0 {
            cell.x0 = rect.x1 - w;
        } else if fl & CENTER != 0 && fl & (LEFT | RIGHT | FILL_H) == 0 {
            let mid = Unit::midpoint(rect.x1, rect.x0);
            cell.x0 = mid - w * 0.5;
            cell.x1 = mid + w * 0.5;
        }
        let mut space = cell.size();
        *i = i.saturating_add(1);
        while let Some(child) = self.layout.node(*i) {
            let fraction = child.dims_bits & DIMS_FRACTION != 0;
            self.size(i, &mut cell, space, node.child_stack());
            if !fraction {
                space = cell.size();
            }
            *i = i.saturating_add(1);
        }
        if fl & STACK_V != 0 {
            rect.trim(h, fl & (BOTTOM | TOP));
        } else if fl & STACK_H != 0 {
            rect.trim(w, fl & (LEFT | RIGHT));
        }
    }

    /// Places child `id` by its margin parameters.
    fn place_child(&mut self, id: u32, fl: u32, rect: &mut Rect4, params: Params) {
        let frames = self.frames;
        let rect = process_frame(rect, fl, params, |ask| frames.native_size(id, ask));
        self.out.push(Placed { id, rect });
    }
}

/// The size a child takes in `rect`: `native`
/// answers its native size for the size asked.
fn frame_size(
    rect: &Rect4,
    fl: u32,
    params: Params,
    native: impl FnOnce([Unit; 2]) -> [Unit; 2],
) -> [Unit; 2] {
    let [rw, rh] = rect.size();
    let [px, py] = params.v;
    let fill_x = fl & FILL_H != 0;
    let fill_y = fl & FILL_V != 0;
    let native = if (fill_x || params.x == Param::Exact) && (fill_y || params.y == Param::Exact) {
        [0.0; 2]
    } else {
        let ask_w = if params.x == Param::Exact { px } else { rw };
        let ask_h = if params.y == Param::Exact { py } else { rh };
        native([ask_w, ask_h])
    };
    let [nw, nh] = native;
    let w = if fill_x { rw } else { params.x.resolve(px, nw) };
    let h = if fill_y { rh } else { params.y.resolve(py, nh) };
    [w, h]
}

/// Places a child in `rect` (y-up) and stacks it off `rect`.
fn process_frame(
    rect: &mut Rect4,
    fl: u32,
    params: Params,
    native: impl FnOnce([Unit; 2]) -> [Unit; 2],
) -> Rect {
    let [rw, rh] = rect.size();
    let fill_x = fl & FILL_H != 0;
    let fill_y = fl & FILL_V != 0;
    let [w, h] = frame_size(rect, fl, params, native);
    // `CENTER` is the only case left.
    let x = if fl & (FILL_H | LEFT) != 0 {
        rect.x0
    } else if fl & RIGHT != 0 {
        rect.x1 - w
    } else {
        (rw - w) * 0.5 + rect.x0
    };
    let y = if fl & (FILL_V | BOTTOM) != 0 {
        rect.y0
    } else if fl & TOP != 0 {
        rect.y1 - h
    } else {
        rect.y0 + (rh - h) * 0.5
    };
    if fl & STACK_H != 0 {
        if fill_x {
            let mid = Unit::midpoint(rect.x1, rect.x0);
            rect.x0 = mid;
            rect.x1 = mid;
        } else {
            rect.trim(w, fl & (LEFT | RIGHT));
        }
    }
    if fl & STACK_V != 0 {
        if fill_y {
            let mid = Unit::midpoint(rect.y1, rect.y0);
            rect.y0 = mid;
            rect.y1 = mid;
        } else {
            rect.trim(h, fl & (BOTTOM | TOP));
        }
    }
    Rect::new(x, y, w, h)
}

/// A child's size parameters: the kind bits (exact x `0x1`, max x `0x2`,
/// min x `0x4`, exact y `0x8`, max y `0x10`, min y `0x20`) and the two values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarginParams {
    /// The kind bits.
    pub kind: u32,
    /// The x and y values.
    pub v: [Unit; 2],
}

impl MarginParams {
    /// No parameters: the native size.
    pub const NATIVE: Self = Self {
        kind: 0,
        v: [0.0; 2],
    };

    /// `{kind, x, y}`.
    #[must_use]
    pub const fn new(kind: u32, v: [Unit; 2]) -> Self {
        Self { kind, v }
    }

    fn params(self) -> Params {
        let axis = |shift: u32| {
            let bits = self.kind >> shift;
            if bits & 1 != 0 {
                Param::Exact
            } else if bits & 2 != 0 {
                Param::Max
            } else if bits & 4 != 0 {
                Param::Min
            } else {
                Param::None
            }
        };
        Params {
            x: axis(0),
            y: axis(3),
            v: self.v,
        }
    }
}

/// The rect a window walks while it places, measures and trims by hand:
/// y-up, starting at `{0, 0, w, h}`. Placed rects come back y-down in the same
/// `[w, h]` box. A copy (`Copy`) serves as a second rect (a button row placed
/// in a copy, then the first's edge set from it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameMargins {
    rect: Rect4,
    height: Unit,
}

impl FrameMargins {
    /// `{0, 0, w, h}`.
    #[must_use]
    pub const fn new([w, h]: [Unit; 2]) -> Self {
        Self {
            rect: Rect4 {
                x0: 0.0,
                y0: 0.0,
                x1: w,
                y1: h,
            },
            height: h,
        }
    }

    /// Trims `a` from `edges` ([`flags`]' edge bits).
    pub fn trim(&mut self, a: Unit, edges: u32) {
        self.rect.trim(a, edges);
    }

    /// Places a child: its rect (y-down); `native` answers its native size for
    /// the size asked.
    pub fn place(
        &mut self,
        flags: u32,
        params: MarginParams,
        native: impl FnOnce([Unit; 2]) -> [Unit; 2],
    ) -> Rect {
        let r = process_frame(&mut self.rect, flags, params.params(), native);
        Rect::new(r.x, self.height - (r.y + r.h), r.w, r.h)
    }

    /// The size [`Self::place`] gives, the child not moved. Assumed: the rect
    /// stacks as a place does.
    pub fn measure(
        &mut self,
        flags: u32,
        params: MarginParams,
        native: impl FnOnce([Unit; 2]) -> [Unit; 2],
    ) -> [Unit; 2] {
        let r = process_frame(&mut self.rect, flags, params.params(), native);
        [r.w, r.h]
    }

    /// The rect's size.
    #[must_use]
    pub fn size(&self) -> [Unit; 2] {
        self.rect.size()
    }

    /// The bottom edge `y0` (y-up).
    #[must_use]
    pub const fn bottom(&self) -> Unit {
        self.rect.y0
    }

    /// The top edge `y1` (y-up).
    #[must_use]
    pub const fn top(&self) -> Unit {
        self.rect.y1
    }

    /// The right edge `x1`.
    #[must_use]
    pub const fn right(&self) -> Unit {
        self.rect.x1
    }

    /// Sets the bottom edge `y0` (y-up).
    pub fn set_bottom(&mut self, y0: Unit) {
        self.rect.y0 = y0;
    }

    /// Sets the top edge `y1` (y-up).
    pub fn set_top(&mut self, y1: Unit) {
        self.rect.y1 = y1;
    }

    /// Sets the right edge `x1`.
    pub fn set_right(&mut self, x1: Unit) {
        self.rect.x1 = x1;
    }
}

/// One axis of the margin parameters (bits exact `0x1`/`0x8`, max `0x2`/`0x10`,
/// min `0x4`/`0x20` for x/y).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Param {
    None,
    Exact,
    Max,
    Min,
}

impl Param {
    /// The size from the param value and the native size.
    fn resolve(self, value: Unit, native: Unit) -> Unit {
        match self {
            Self::None => native,
            Self::Exact => value,
            Self::Max => value.min(native),
            Self::Min => value.max(native),
        }
    }
}

/// The margin parameters.
#[derive(Clone, Copy, Debug)]
struct Params {
    x: Param,
    y: Param,
    v: [Unit; 2],
}

/// One axis of the margin parameters from a child's dims: exact when
/// the dims are exact and the axis does not fill, else min, else max with the
/// margins taken off.
fn param(dims_bits: u8, dim: Unit, exact: bool, margin: Unit) -> (Param, Unit) {
    if dim == 0.0 {
        (Param::None, dim)
    } else if exact {
        (Param::Exact, dim)
    } else if dims_bits & DIMS_MIN != 0 {
        (Param::Min, dim)
    } else {
        (Param::Max, (dim - margin).max(0.0))
    }
}

#[cfg(test)]
mod tests;
