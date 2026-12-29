#![no_main]

use eden_assets::material::dx9s::program::{MAX_STAGES, read};
use eden_assets::material::dx9s::ps::decode;
use libfuzzer_sys::fuzz_target;

// `.amat` `DX9S` chunks and the D3D9 pixel programs inside them: self-relative
// tables, presence-mask blocks and a token stream, all straight off disk. A read
// that succeeds must name only programs it holds and stay within the client's
// 7-stage bound; a decode must yield no more instructions than tokens. The same
// bytes are also decoded as a token stream on their own, so the decoder sees
// streams no reader would hand it.
fuzz_target!(|data: &[u8]| {
    if let Ok(Some(material)) = read(data) {
        for pass in material.techniques.iter().flat_map(|t| &t.passes) {
            assert!(usize::try_from(pass.pixel_shader).is_ok_and(|i| i < material.shaders.len()));
            assert!(pass.stage_keys.len() <= MAX_STAGES);
            assert_eq!(pass.stage_keys.len(), pass.stage_transforms.len());
        }
        for shader in &material.shaders {
            if let Ok(program) = decode(&shader.tokens) {
                assert!(program.instructions.len() < shader.tokens.len());
            }
        }
    }
    let tokens: Vec<u32> = data
        .chunks_exact(4)
        .filter_map(|w| <[u8; 4]>::try_from(w).ok().map(u32::from_le_bytes))
        .collect();
    if let Ok(program) = decode(&tokens) {
        assert!(program.instructions.len() < tokens.len());
    }
});
