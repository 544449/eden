use super::{
    ConstantBinding, ConstantSource, ENGINE_CONSTANTS,
    GR_LIGHT_DIR_DIFFUSE0 as LIGHT_DIR_DIFFUSE_0, GR_MODEL_COLOR as MODEL_COLOR, bindings,
    engine_id,
};

/// **The engine list**: 55 names, every one unique and `"gr"`-prefixed, each
/// resolving to its own index, and the two ids the map draw fills by name.
/// Fails on a duplicate or misspelt name, or an id that is not the name's
/// index.
#[test]
fn every_engine_name_is_unique_gr_and_its_own_id() {
    assert_eq!(ENGINE_CONSTANTS.len(), 55);
    for (i, name) in ENGINE_CONSTANTS.iter().enumerate() {
        assert!(name.starts_with("gr"), "{name}");
        assert_eq!(
            engine_id(name).map(usize::from),
            Some(i),
            "{name} is not unique"
        );
    }
    assert_eq!(engine_id("grModelColor"), Some(MODEL_COLOR));
    assert_eq!(engine_id("grLightDirDiffuse0"), Some(LIGHT_DIR_DIFFUSE_0));
    assert_eq!(engine_id("grLightDirDiffuse8"), None);
    assert_eq!(engine_id("grmodelcolor"), None);
}

/// **A word is `start | count << 16`, and a name is engine only when it is
/// in the table** — `"grFoo"` and `"color"` are material-local. Fails with the
/// halves swapped, the prefix taken as enough, or a case-folded match.
#[test]
fn constants_bind_by_register_and_name() {
    let table = vec![
        ("grModelColor".to_owned(), 0x0001_0000),
        ("grLightDirDiffuse0".to_owned(), 0x0001_0002),
        ("spec".to_owned(), 0x0002_0003),
        ("grFoo".to_owned(), 0x0001_0005),
        ("grmodelcolor".to_owned(), 0x0001_0006),
    ];
    assert_eq!(
        bindings(&table),
        vec![
            ConstantBinding {
                register: 0,
                count: 1,
                source: ConstantSource::Engine(MODEL_COLOR)
            },
            ConstantBinding {
                register: 2,
                count: 1,
                source: ConstantSource::Engine(LIGHT_DIR_DIFFUSE_0)
            },
            ConstantBinding {
                register: 3,
                count: 2,
                source: ConstantSource::Material("spec".to_owned())
            },
            ConstantBinding {
                register: 5,
                count: 1,
                source: ConstantSource::Material("grFoo".to_owned())
            },
            ConstantBinding {
                register: 6,
                count: 1,
                source: ConstantSource::Material("grmodelcolor".to_owned())
            },
        ]
    );
}
