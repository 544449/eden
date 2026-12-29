//! The compiled GLSL libraries linked into a module (the sun's shadow, the weather's surfaces, the light of fires) and what goes into them.

use super::{Emitter, Usage, built};
use crate::dx9s::{
    LIGHT_LOCATION, LIT_LOCATION, MAX_COLOURS, SURFACE_INPUTS, SURFACE_LOCATION, TranslateError,
};
use rspirv::dr::Operand;
use rspirv::spirv::{Decoration, StorageClass, Word};
use std::collections::HashMap;

/// `dx9s_surface.frag`, compiled (the weather's surfaces as
/// a library, [`Emitter::link_surface`]).
pub(super) const SURFACE_LIBRARY: &[u8] = include_bytes!("../../../shaders/dx9s_surface.frag.spv");

/// `dx9s_light.frag`, compiled (the sun's shadow and the screen AO as a
/// library, [`Emitter::link_light`]).
pub(super) const LIGHT_LIBRARY: &[u8] = include_bytes!("../../../shaders/dx9s_light.frag.spv");

/// The linked library's `game_in_*` globals the inputs at [`SURFACE_LOCATION`]
/// are stored into (in the same order), the sun's shadow's, the colour and
/// gloss globals, those for the colour without the light of fires and by day
/// and whether those two are needed,
/// the globals for the colour inputs and what they take more: with the fires,
/// and for each of those two; `game_dx9s_footprint`, `game_dx9s_fires` and `game_dx9s_surface`.
#[derive(Clone, Copy)]
pub(super) struct SurfaceVars {
    pub(super) globals: [Word; SURFACE_INPUTS as usize],
    pub(super) sun: Word,
    pub(super) colour: Word,
    pub(super) gloss: Word,
    pub(super) twins: [Word; 2],
    pub(super) join: Word,
    pub(super) lights: [Word; MAX_COLOURS as usize],
    pub(super) fires: [[Word; MAX_COLOURS as usize]; 3],
    pub(super) footprint: Word,
    pub(super) light: Word,
    pub(super) function: Word,
}

/// The linked light library: the inputs at [`SURFACE_LOCATION`] and their
/// `game_in_*` globals, [`SUN_LOCATION`]'s, [`LIT_LOCATION`]'s and
/// [`LIGHT_LOCATION`]'s with theirs (no input for the last where it holds the
/// painted light), the globals of the colour inputs, that of the sun's shadow
/// here, and `game_dx9s_light`.
#[derive(Clone, Copy)]
pub(super) struct LightVars {
    pub(super) inputs: [Word; SURFACE_INPUTS as usize],
    pub(super) globals: [Word; SURFACE_INPUTS as usize],
    pub(super) over: [Word; 2],
    pub(super) lit: [Word; 2],
    pub(super) facing: (Option<Word>, Word),
    pub(super) lights: [Word; MAX_COLOURS as usize],
    pub(super) sun: Word,
    pub(super) function: Word,
}

/// A library's functions and globals by name, where they were linked.
pub(super) type Linked = HashMap<String, Word>;

/// The word linked as `name`.
pub(super) fn linked(names: &Linked, name: &str) -> Result<Word, TranslateError> {
    names
        .get(name)
        .copied()
        .ok_or_else(|| TranslateError::Build(format!("a linked library has no {name}")))
}

impl Emitter<'_> {
    /// `dx9s_light.frag`'s compiled module linked into this one, with the inputs
    /// it reads, where something takes the sun's shadow: a colour input
    /// ([`Options::ao`]), a sun constant ([`Options::sun`]) or the weather
    /// ([`Options::surface`]).
    pub(super) fn link_light(&mut self, usage: &Usage) -> Result<(), TranslateError> {
        static LIBRARY: std::sync::OnceLock<Result<rspirv::dr::Module, String>> =
            std::sync::OnceLock::new();
        let lit = self.options.ao && !usage.colours.is_empty();
        if !lit && self.options.sun == 0 && !self.options.surface {
            return Ok(());
        }
        let names = self.link(&LIBRARY, LIGHT_LIBRARY)?;
        let mut location = SURFACE_LOCATION;
        let inputs = [(); SURFACE_INPUTS as usize].map(|()| {
            let var = self.located(self.ty.in_vec4, location);
            location = location.saturating_add(1);
            var
        });
        let over = [self.sun_input(), linked(&names, "game_in_over")?];
        let word = self.located(self.ty.in_u32, LIT_LOCATION);
        self.b.decorate(word, Decoration::Flat, []);
        // A painted pass reads no lit colour, and its light is at that place.
        let facing =
            (self.vars.painted.is_none()).then(|| self.located(self.ty.in_vec4, LIGHT_LOCATION));
        self.vars.light = Some(LightVars {
            inputs,
            globals: [
                linked(&names, "game_in_world")?,
                linked(&names, "game_in_normal")?,
            ],
            over,
            lit: [word, linked(&names, "game_in_lit")?],
            facing: (facing, linked(&names, "game_in_facing")?),
            lights: [
                linked(&names, "game_in_light_0")?,
                linked(&names, "game_in_light_1")?,
            ],
            sun: linked(&names, "game_sun_here")?,
            function: linked(&names, "game_dx9s_light(")?,
        });
        Ok(())
    }

    /// The linked light library.
    pub(super) fn light(&self) -> Result<LightVars, TranslateError> {
        self.vars
            .light
            .ok_or_else(|| TranslateError::Build("the light library is not linked".into()))
    }

    /// The compiled `library` linked into this module: its types (shared where
    /// this module has them), its constants, its globals (blocks, maps and the
    /// `game_in_*` hand-over) with their decorations, and every function but its
    /// `main`. glslang wrote it, so what it includes is that code itself. Parsed
    /// once into `parsed`: every translated module links the same ones.
    #[allow(clippy::too_many_lines, reason = "`link`'s steps in order, each named")]
    pub(super) fn link(
        &mut self,
        parsed: &'static std::sync::OnceLock<Result<rspirv::dr::Module, String>>,
        library: &[u8],
    ) -> Result<Linked, TranslateError> {
        use rspirv::spirv::Op as SpvOp;
        let refused = |what: &str| TranslateError::Build(format!("a linked library: {what}"));
        let library = parsed
            .get_or_init(|| rspirv::dr::load_bytes(library).map_err(|e| e.to_string()))
            .as_ref()
            .map_err(|error| refused(error))?;
        let id_of = |operand: Option<&Operand>| match operand {
            Some(&Operand::IdRef(id)) => Some(id),
            _ => None,
        };
        let main = library
            .entry_points
            .first()
            .and_then(|entry| id_of(entry.operands.get(1)))
            .ok_or_else(|| refused("no entry point"))?;
        let mut ids: HashMap<Word, Word> = library
            .ext_inst_imports
            .iter()
            .filter_map(|import| Some((import.result_id?, self.glsl)))
            .collect();
        let relink = |inst: &mut rspirv::dr::Instruction, ids: &HashMap<Word, Word>| {
            let link = |id: &mut Word| match ids.get(id) {
                Some(&new) => {
                    *id = new;
                    Ok(())
                }
                None => Err(refused("an id is used before it is linked")),
            };
            if let Some(ty) = inst.result_type.as_mut() {
                link(ty)?;
            }
            if let Some(id) = inst.result_id.as_mut() {
                link(id)?;
            }
            for operand in &mut inst.operands {
                if let Operand::IdRef(id) | Operand::IdScope(id) | Operand::IdMemorySemantics(id) =
                    operand
                {
                    link(id)?;
                }
            }
            Ok::<(), TranslateError>(())
        };
        // Types, constants and globals, in the library's order (each defined
        // before its use). Its stage inputs and output stay behind with its
        // `main`.
        let mut left = std::collections::HashSet::new();
        for inst in &library.types_global_values {
            let Some(old) = inst.result_id else {
                continue;
            };
            if inst.class.opcode == SpvOp::Variable
                && matches!(
                    inst.operands.first(),
                    Some(Operand::StorageClass(
                        StorageClass::Input | StorageClass::Output
                    ))
                )
            {
                left.insert(old);
                continue;
            }
            let mut copy = inst.clone();
            copy.result_id = None;
            relink(&mut copy, &ids)?;
            // A non-aggregate type is declared once in a module.
            let shared = matches!(
                inst.class.opcode,
                SpvOp::TypeVoid
                    | SpvOp::TypeBool
                    | SpvOp::TypeInt
                    | SpvOp::TypeFloat
                    | SpvOp::TypeVector
                    | SpvOp::TypeMatrix
                    | SpvOp::TypeImage
                    | SpvOp::TypeSampler
                    | SpvOp::TypeSampledImage
                    | SpvOp::TypePointer
                    | SpvOp::TypeFunction
            );
            let new = if let Some(id) = shared.then(|| self.b.dedup_insert_type(&copy)).flatten() {
                id
            } else {
                let id = self.b.id();
                copy.result_id = Some(id);
                self.b.module_mut().types_global_values.push(copy);
                id
            };
            ids.insert(old, new);
        }
        // Functions: every result id anew first (a branch names a later
        // label), then the bodies.
        let functions: Vec<&rspirv::dr::Function> = library
            .functions
            .iter()
            .filter(|f| f.def.as_ref().and_then(|def| def.result_id) != Some(main))
            .collect();
        for function in &functions {
            let results = function
                .def
                .iter()
                .chain(&function.parameters)
                .chain(
                    function
                        .blocks
                        .iter()
                        .flat_map(|block| block.label.iter().chain(&block.instructions)),
                )
                .filter_map(|inst| inst.result_id);
            for old in results {
                let new = self.b.id();
                ids.insert(old, new);
            }
        }
        // After them: a `precise` value inside a function is decorated too.
        for inst in &library.annotations {
            if id_of(inst.operands.first()).is_some_and(|target| left.contains(&target)) {
                continue;
            }
            let mut copy = inst.clone();
            relink(&mut copy, &ids)?;
            self.b.module_mut().annotations.push(copy);
        }
        for function in functions {
            let mut copy = function.clone();
            for inst in copy
                .def
                .iter_mut()
                .chain(&mut copy.parameters)
                .chain(copy.end.iter_mut())
            {
                relink(inst, &ids)?;
            }
            for block in &mut copy.blocks {
                for inst in block.label.iter_mut().chain(&mut block.instructions) {
                    relink(inst, &ids)?;
                }
            }
            self.b.module_mut().functions.push(copy);
        }
        Ok(library
            .debug_names
            .iter()
            .filter(|name| name.class.opcode == SpvOp::Name)
            .filter_map(|name| match name.operands.as_slice() {
                [Operand::IdRef(id), Operand::LiteralString(text)] => {
                    Some((text.clone(), *ids.get(id)?))
                }
                _ => None,
            })
            .collect())
    }

    /// With [`Options::surface`], `dx9s_surface.frag`'s compiled module linked
    /// into this one: the weather's surfaces and the light of fires.
    pub(super) fn link_surface(&mut self) -> Result<(), TranslateError> {
        static LIBRARY: std::sync::OnceLock<Result<rspirv::dr::Module, String>> =
            std::sync::OnceLock::new();
        if !self.options.surface {
            return Ok(());
        }
        let names = self.link(&LIBRARY, SURFACE_LIBRARY)?;
        let linked = |name: &str| linked(&names, name);
        let globals = [linked("game_in_world")?, linked("game_in_normal")?];
        let sun = linked("game_in_sun")?;
        let (colour, gloss, footprint, light, function) = (
            linked("game_in_colour")?,
            linked("game_in_gloss")?,
            linked("game_dx9s_footprint(")?,
            linked("game_dx9s_fires(")?,
            linked("game_dx9s_surface(")?,
        );
        let twins = [linked("game_in_without")?, linked("game_in_by_day")?];
        let join = linked("game_fires_join")?;
        let lights = [linked("game_in_light_0")?, linked("game_in_light_1")?];
        let fires = [
            [linked("game_fires_0")?, linked("game_fires_1")?],
            [linked("game_without_0")?, linked("game_without_1")?],
            [linked("game_by_day_0")?, linked("game_by_day_1")?],
        ];
        self.vars.surface = Some(SurfaceVars {
            globals,
            sun,
            colour,
            gloss,
            twins,
            join,
            lights,
            fires,
            footprint,
            light,
            function,
        });
        Ok(())
    }

    /// Hands the vertex stage's inputs to the linked surface library and takes
    /// the pixel's footprint: at the top of `main`, because a derivative after
    /// a `texkill` or the alpha test discarded a pixel of the quad is undefined.
    pub(super) fn surface_inputs(&mut self) -> Result<(), TranslateError> {
        let Some(surface) = self.vars.surface else {
            return Ok(());
        };
        let light = self.light()?;
        for (input, global) in light
            .inputs
            .into_iter()
            .zip(surface.globals)
            .chain([(light.sun, surface.sun)])
        {
            let value = self.load(self.ty.vec4, input)?;
            self.store(global, value)?;
        }
        built(
            self.b
                .function_call(self.ty.void, None, surface.footprint, []),
        )?;
        Ok(())
    }

    /// Hands the vertex stage's inputs to the linked light library and takes the
    /// colour inputs as the sun's shadow and the screen AO leave them, at the top
    /// of `main`, so every later block sees them.
    pub(super) fn light_inputs(&mut self) -> Result<(), TranslateError> {
        let Some(light) = self.vars.light else {
            return Ok(());
        };
        let none = self.splat(0.0);
        let [over, over_global] = light.over;
        for (input, global) in light
            .inputs
            .into_iter()
            .zip(light.globals)
            .chain([(over, over_global)])
        {
            let value = self.load(self.ty.vec4, input)?;
            self.store(global, value)?;
        }
        let [lit, lit_global] = light.lit;
        let value = self.load(self.ty.u32, lit)?;
        self.store(lit_global, value)?;
        let (facing, facing_global) = light.facing;
        let value = match facing {
            Some(input) => self.load(self.ty.vec4, input)?,
            None => none,
        };
        self.store(facing_global, value)?;
        for (v, global) in (0_u16..).zip(light.lights) {
            let value = match self.vars.colours.get(&v) {
                Some(&var) => self.load(self.ty.vec4, var)?,
                None => none,
            };
            self.store(global, value)?;
        }
        built(self.b.function_call(self.ty.void, None, light.function, []))?;
        if !self.options.ao {
            return Ok(());
        }
        for (v, global) in (0_u16..).zip(light.lights) {
            if self.vars.colours.contains_key(&v) {
                let value = self.load(self.ty.vec4, global)?;
                self.vars.colour_values.insert(v, value);
            }
        }
        Ok(())
    }

    /// Calls `game_dx9s_fires` over the colour inputs, after the shadow and the AO, and gives
    /// each one that takes the light of fires with its value without it. None
    /// where the light is painted: there the epilogue adds it. At the top of
    /// `main`, as [`Self::surface_inputs`]: it takes derivatives.
    pub(super) fn fire_colours(&mut self) -> Result<Vec<(u16, Word)>, TranslateError> {
        let Some(surface) = self.vars.surface else {
            return Ok(Vec::new());
        };
        let none = self.splat(0.0);
        let mut read = Vec::new();
        for (v, global) in (0_u16..).zip(surface.lights) {
            let value = match (self.vars.colour_values.get(&v), self.vars.colours.get(&v)) {
                (Some(&value), _) => value,
                (None, Some(&var)) => self.load(self.ty.vec4, var)?,
                (None, None) => none,
            };
            self.store(global, value)?;
            if self.vars.painted.is_none() && self.vars.colours.contains_key(&v) {
                read.push((v, value));
            }
        }
        built(self.b.function_call(self.ty.void, None, surface.light, []))?;
        Ok(read)
    }

    /// The colour inputs `own` with what the globals `fires` add to each.
    /// Without a light they add 0.
    pub(super) fn light_colours(
        &mut self,
        own: &[(u16, Word)],
        fires: [Word; MAX_COLOURS as usize],
    ) -> Result<(), TranslateError> {
        for &(v, value) in own {
            if let Some(&fires) = fires.get(usize::from(v)) {
                let lit = self.plus(value, fires)?;
                self.vars.colour_values.insert(v, lit);
            }
        }
        Ok(())
    }

    /// The `vec4` `value` and the one in the variable `more`.
    pub(super) fn plus(&mut self, value: Word, more: Word) -> Result<Word, TranslateError> {
        let more = self.load(self.ty.vec4, more)?;
        built(self.b.f_add(self.ty.vec4, None, value, more))
    }

    /// Constant `c#`'s value as the program reads it: the sun's colour
    /// ([`Options::sun`]) times the sun's shadow here (OURS:
    /// the shadow scales the SUN term, here where the pixel program lights);
    /// any other unchanged.
    pub(super) fn sun_shadowed(
        &mut self,
        register: u16,
        value: Word,
    ) -> Result<Word, TranslateError> {
        let sun = self
            .options
            .sun
            .checked_shr(u32::from(register))
            .is_some_and(|bits| bits & 1 != 0);
        let (true, Some(light)) = (sun, self.vars.light) else {
            return Ok(value);
        };
        let shadow = self.load(self.ty.vec4, light.sun)?;
        built(self.b.f_mul(self.ty.vec4, None, value, shadow))
    }
}
