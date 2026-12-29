//! Every test builds its own headless device, so the device-wide counters
//! start at zero in each and parallel tests cannot move them.
#![allow(clippy::expect_used, reason = "tests")]

use std::sync::{Arc, Barrier};

use crate::gpu_tests::device_or_skip;
use crate::light::rig_uniform;
use crate::{DepthAttachment, OffscreenTarget, RenderDevice, Scene, SceneCamera};

const EXTENT: [u32; 2] = [64, 64];

/// Blended props get wet
/// too: **a blended draw's pair half has a surface twin, and an
/// over-blended translated pass takes the weather**. The pair programs'
/// twins are pair programs on the same layout, and their twin's pair program
/// is the plain one.
/// A translated pass keeps the no-weather bit (0x800) only where it does
/// not write its own colour (additive, modulate).
#[test]
fn a_blended_draw_takes_the_weather_on_its_own_colour() {
    use super::{Program, Surfaces};
    use crate::mesh::{Blend, BlendFactor};
    let pair = Program::BindlessOit;
    let twin = Program::BindlessOitSurface(Surfaces::Weather);
    assert_eq!(pair.with(Surfaces::Weather), twin);
    assert!(twin.is_oit());
    assert_eq!(twin.oit(), pair);
    let config = [2, 1, 3, 0x101];
    let blend = |src, dst| Some(Blend { src, dst });
    for (b, dry) in [
        (None, false),
        (
            blend(BlendFactor::SrcAlpha, BlendFactor::InvSrcAlpha),
            false,
        ),
        (blend(BlendFactor::One, BlendFactor::One), true),
        (blend(BlendFactor::SrcAlpha, BlendFactor::One), true),
        (blend(BlendFactor::DestColour, BlendFactor::Zero), true),
    ] {
        let out = crate::dx9s::vertex::surface_config(config, b);
        assert_eq!(out[3] & 0x800 != 0, dry, "{b:?}");
    }
    let Some(device) = device_or_skip("the pair program's surface twin") else {
        return;
    };
    let pipelines = device.mesh_pipelines();
    let twin = pipelines.program(twin).expect("the twin");
    let pair = pipelines.program(pair).expect("the pair");
    assert!(Arc::ptr_eq(&twin.layout, &pair.layout));
}

/// **The weather's pipelines are those from before the fires gave light**:
/// their `GAME_SURFACE` is still 1, solid and pair, the lights' is another
/// bit, and the plain programs have none. The key log's bytes of the weather
/// stay, so a log written before still names them.
///
/// Fails when `Surfaces::constant` gives `Weather` 3.
#[test]
fn the_weather_pipelines_are_unchanged() {
    use super::{Program, Surfaces};
    use vulkano::shader::SpecializationConstant::I32;
    for (surfaces, constant) in [
        (Surfaces::Weather, 1),
        (Surfaces::Lights, 2),
        (Surfaces::Both, 3),
    ] {
        assert_eq!(surfaces.constant(), constant, "{surfaces:?}");
    }
    assert_eq!(Program::Bindless.with(Surfaces::Weather).log_byte(), 3);
    assert_eq!(Program::BindlessOit.with(Surfaces::Weather).log_byte(), 4);
    let Some(device) = device_or_skip("the weather's programs") else {
        return;
    };
    let constant = |program| {
        let held = device.mesh_pipelines().program(program).expect("a program");
        let info = held.fragment.module().specialization_info();
        info.get(&crate::shadow::surface::SURFACE_CONSTANT_ID)
            .copied()
    };
    for plain in [Program::Bindless, Program::BindlessOit] {
        let of = |surfaces| constant(plain.with(surfaces));
        assert_eq!(of(Surfaces::Weather), Some(I32(1)), "{plain:?}");
        assert_eq!(of(Surfaces::Lights), Some(I32(2)), "{plain:?}");
        assert_eq!(of(Surfaces::Both), Some(I32(3)), "{plain:?}");
        assert!(matches!(constant(plain), None | Some(I32(0))), "{plain:?}");
    }
}

fn framing() -> SceneCamera {
    SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_6,
    }
}

/// A scene on its own offscreen target holding the placeholder prism.
fn prism_scene(device: &RenderDevice) -> (OffscreenTarget, Scene) {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target with depth");
    let depth = DepthAttachment::new(device).expect("a depth format");
    let mut scene =
        Scene::new(device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");
    scene.load_placeholder().expect("the prism loads");
    (target, scene)
}

fn record(target: &OffscreenTarget, scene: &mut Scene) {
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target
        .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
        .expect("the render pass begins");
    scene
        .record(&mut builder, EXTENT)
        .expect("the scene records");
    target.finish(builder).expect("submit and read back");
}

/// The contract: a scene prepared at load records with no build.
/// Fails if `prepare_pipelines` asks for nothing: the record builds, so
/// `in_record` moves.
#[test]
fn a_prepared_scene_records_without_building_a_pipeline() {
    let Some(device) = device_or_skip("a prepared scene") else {
        return;
    };
    let (target, mut scene) = prism_scene(&device);
    let asked = scene.prepare_pipelines().expect("the pipelines build");
    let prepared = device.pipeline_stats();
    assert!(asked >= 1, "the prism asks for a pipeline");
    // The prism writes whole, so its fade
    // key (`FADE_BLEND`) is asked beside its own.
    assert_eq!(prepared.at_load, 2, "two keys, each built once at load");
    record(&target, &mut scene);
    record(&target, &mut scene);
    assert_eq!(
        device.pipeline_stats().in_record,
        prepared.in_record,
        "a prepared scene must record without building"
    );
}

/// The positive control for the counter the frame report reads: an
/// unprepared scene's first record builds, and says so; its second does
/// not.
#[test]
fn an_unprepared_record_counts_its_build_once() {
    let Some(device) = device_or_skip("an unprepared record") else {
        return;
    };
    let (target, mut scene) = prism_scene(&device);
    record(&target, &mut scene);
    let first = device.pipeline_stats();
    assert_eq!(first.in_record, 1, "the first record built the prism's key");
    assert_eq!(first.at_load, 0);
    record(&target, &mut scene);
    assert_eq!(
        device.pipeline_stats().in_record,
        1,
        "built once, then held"
    );
}

/// Two scenes on one device, on two targets whose render passes are
/// compatible, share the pipeline: the second prepares nothing new and
/// records nothing new. Fails if every subpass gets its own class: `at_load`
/// reads 2.
#[test]
fn a_second_scene_on_the_device_builds_nothing_new() {
    let Some(device) = device_or_skip("two scenes, one device") else {
        return;
    };
    let (_first_target, first) = prism_scene(&device);
    let (second_target, mut second) = prism_scene(&device);
    first.prepare_pipelines().expect("the first scene prepares");
    let after_first = device.pipeline_stats();
    second
        .prepare_pipelines()
        .expect("the second scene prepares");
    record(&second_target, &mut second);
    let after_second = device.pipeline_stats();
    assert_eq!(after_second.at_load, after_first.at_load, "no second build");
    assert_eq!(after_second.in_record, 0, "and none while recording");
    assert!(
        after_second.reused > after_first.reused,
        "the second was answered"
    );
}

/// Two threads preparing the same key meet in the registry and build it
/// once: a pre-warm thread and a loader do exactly this.
#[test]
fn two_threads_asking_for_one_key_build_it_once() {
    let Some(device) = device_or_skip("two preparing threads") else {
        return;
    };
    let (_a_target, a) = prism_scene(&device);
    let (_b_target, b) = prism_scene(&device);
    let barrier = Arc::new(Barrier::new(2));
    std::thread::scope(|scope| {
        for scene in [&a, &b] {
            let barrier = Arc::clone(&barrier);
            scope.spawn(move || {
                barrier.wait();
                scene.prepare_pipelines().expect("the scene prepares");
            });
        }
    });
    let stats = device.pipeline_stats();
    // The prism's two keys (its own and its fade's).
    assert_eq!(stats.at_load, 2, "one build for each key");
    assert_eq!(stats.reused, 2, "the other thread's asks were answered");
}

/// The shadow casters' pipelines prepared at load are the ones the shadow
/// record asks for: the prism is drawn into the light box and nothing is
/// built. Fails if `ShadowMap::prepare_pipelines` keys a posed-less caster with
/// a group offset: the record builds its own.
#[test]
fn prepared_shadow_casters_record_without_a_build() {
    use vulkano::command_buffer::{AutoCommandBufferBuilder, CommandBufferUsage};

    use crate::shadow::{ShadowMap, settings::ShadowMode, settings::ShadowSettings};

    let Some(device) = device_or_skip("prepared shadow casters") else {
        return;
    };
    let (_target, scene) = prism_scene(&device);
    let casters = scene.shadow_casters();
    assert!(!casters.is_empty(), "the prism casts");
    let mut shadow = ShadowMap::new(&device, ShadowMode::Dynamic, ShadowSettings::SHIPPED)
        .expect("a shadow map");
    let keys = shadow
        .prepare_pipelines(false, &casters)
        .expect("the casters prepare");
    // The indirect key alone (the per-caster one is gone),
    // and the contact prepass's own one.
    assert_eq!(keys, 2);
    let before = device.pipeline_stats();

    // An eye 600 units off the prism, looking at it, under a game sun.
    let eye = [0.0_f32, -600.0, -300.0];
    let toward = [-eye[0], -eye[1], -75.0 - eye[2]];
    let [near, far] = crate::camera::CLIENT_NEAR_FAR;
    let camera = crate::camera::camera(
        [0.0; 3],
        toward,
        [0.0, 0.0, -1.0],
        std::f32::consts::FRAC_PI_6,
        1.0,
        near,
        far,
    )
    .expect("a camera");
    let flat = camera.to_col_major_array();
    let mut view_proj = [[0.0_f32; 4]; 4];
    for (column, chunk) in view_proj.iter_mut().zip(flat.as_chunks::<4>().0.iter()) {
        column.copy_from_slice(chunk);
    }
    shadow
        .update(
            &crate::terrain::pass::CameraRelative::new(view_proj, eye),
            [0.6, 0.0, 0.8],
        )
        .expect("the box fits");
    let mut builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .expect("a command buffer");
    let stats = shadow
        .record(&mut builder, None, &casters)
        .expect("the casters record");
    // Once per cascade whose box holds it.
    assert!(
        stats.casters >= 1,
        "the prism was drawn, so its key was asked"
    );
    assert_eq!(
        device.pipeline_stats().in_record,
        before.in_record,
        "a prepared caster must record without building"
    );
}

/// A build that panics leaves no `Building` slot behind. The next
/// ask, on another thread, builds the key itself within a bounded time
/// rather than waiting forever. Fails if `Claim::drop` does nothing: the second
/// ask never returns (the timeout below fails).
#[test]
fn a_panicking_build_does_not_strand_the_next_ask() {
    use std::sync::mpsc;
    use std::time::Duration;

    let Some(device) = device_or_skip("a panicking build") else {
        return;
    };
    let (_target, scene) = prism_scene(&device);
    device.mesh_pipelines().panic_next_build();
    let panicked =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scene.prepare_pipelines()));
    assert!(panicked.is_err(), "the armed build panicked");

    // A detached thread, not a scoped one: a stranded slot would block
    // the prepare forever, and a scope would wait for it at its end.
    let scene = Arc::new(scene);
    let (send, answer) = mpsc::channel();
    let asking = Arc::clone(&scene);
    std::thread::spawn(move || {
        let _ = send.send(asking.prepare_pipelines().is_ok());
    });
    let result = answer.recv_timeout(Duration::from_secs(30));
    assert_eq!(result, Ok(true), "the next ask built the key");
    // The panicked build is not counted; the next ask builds the prism's
    // two keys (its own and its fade's).
    assert_eq!(
        device.pipeline_stats().at_load,
        2,
        "only the rebuild completed"
    );
}

/// A background build that panics marks its slot failed: one worker is
/// started, the slot leaves `started` and joins `failed`, and later asks
/// start no worker. **Fails if** the panic leaves the slot started for good,
/// or a failed slot is built again on every ask.
#[test]
fn a_failed_background_build_is_not_retried() {
    use std::num::NonZeroU16;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use eden_assets::model::MeshDesc;

    use super::{MeshPipelines, Program};

    let Some(device) = device_or_skip("a failed background build") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
    let registry = device.mesh_pipelines_shared();
    let key = super::super::pipeline_key(MeshDesc::bare(
        3,
        NonZeroU16::new(12).expect("12 is not zero"),
        3,
    ));
    let slot = (Program::Bindless, key, registry.class_of(target.subpass()));
    let ask = || {
        MeshPipelines::ready_or_build(registry, Program::Bindless, key, target.subpass())
            .expect("a worker starts")
    };
    registry.panic_next_build();
    assert!(ask().is_none(), "the first ask starts the build");
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !super::lock(&registry.failed).contains(&slot) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        super::lock(&registry.failed).contains(&slot),
        "the slot ends failed"
    );
    for _ in 0..3 {
        assert!(ask().is_none(), "a failed slot draws nothing");
    }
    assert!(
        super::lock(&registry.started).is_empty(),
        "nothing left started"
    );
    assert_eq!(registry.workers.load(Ordering::Relaxed), 1, "one worker");
}

/// A record that waits for another thread's build of the same key is
/// counted as a record wait, not hidden in `reused`.
#[test]
fn a_record_that_waits_for_a_build_is_counted() {
    use std::num::NonZeroU16;
    use std::time::Duration;

    use eden_assets::model::MeshDesc;

    use super::{BuildSite, Program, Slot};

    let Some(device) = device_or_skip("a waiting record") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
    let registry = device.mesh_pipelines();
    let class = registry.class_of(target.subpass());
    let key = super::super::pipeline_key(MeshDesc::bare(
        3,
        NonZeroU16::new(12).expect("12 is not zero"),
        3,
    ));
    let slot = (Program::Bindless, key, class);
    // Another thread's build in progress, as the registry marks it.
    super::lock(&registry.slots).insert(slot, Slot::Building);
    std::thread::scope(|scope| {
        let asked = scope.spawn(|| {
            registry.pipeline(
                Program::Bindless,
                key,
                class,
                target.subpass(),
                BuildSite::Record,
            )
        });
        // Until the asker is really waiting (bounded). It bumps the
        // counter with the slots lock held, and the condvar releases that
        // lock only as it waits, so the removal below cannot overtake it.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while registry.waiting.load(std::sync::atomic::Ordering::Relaxed) == 0
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        // The other thread gives up without a pipeline: the waiter builds it.
        super::lock(&registry.slots).remove(&slot);
        registry.built.notify_all();
        asked
            .join()
            .expect("no panic")
            .expect("the waiter built it");
    });
    let stats = device.pipeline_stats();
    assert_eq!(stats.record_waits, 1, "the wait is counted");
    assert!(stats.record_wait_ms > 0.0, "with its time");
    assert_eq!(stats.in_record, 1, "and the build it then did itself");
}

/// Render-pass classes follow vulkano's compatibility: the same colour
/// and depth formats are one class, a different colour format is another.
#[test]
fn render_pass_classes_follow_compatibility() {
    let Some(device) = device_or_skip("render pass classes") else {
        return;
    };
    let depth_format = DepthAttachment::new(&device)
        .expect("a depth format")
        .format();
    let pass = |colour: vulkano::format::Format| {
        let render_pass = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                color: { format: colour, samples: 1, load_op: Clear, store_op: Store },
                zbuf: { format: depth_format, samples: 1, load_op: Clear, store_op: DontCare },
            },
            pass: { color: [color], depth_stencil: {zbuf} },
        )
        .expect("a render pass");
        vulkano::render_pass::Subpass::from(render_pass, 0).expect("subpass 0")
    };
    let registry = device.mesh_pipelines();
    let rgba = registry.class_of(&pass(vulkano::format::Format::R8G8B8A8_UNORM));
    let rgba_again = registry.class_of(&pass(vulkano::format::Format::R8G8B8A8_UNORM));
    let bgra = registry.class_of(&pass(vulkano::format::Format::B8G8R8A8_UNORM));
    assert_eq!(rgba, rgba_again, "compatible passes share a class");
    assert_ne!(rgba, bgra, "an incompatible pass does not");
}
