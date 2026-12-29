//! The guild window's cape pictures: each guild's cape as the flat upright
//! picture the window draws, small in an ally's row and large and dimmed
//! behind the pages. Built once per cape on a thread of its own, never on the
//! frame that opens the window, and dropped when no guild shown wears it.

use std::collections::BTreeSet;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use eden_client::tabard::{EmblemImage, GuildTabard, STYLE_FULL_RES, TeamTabard, portrait};
use eden_client::ui_art::{UiArt, UiImage};
use eden_ui::game::Resources;

/// The backdrop's soft-edged grey picture, multiplied over the cape's colour
/// and opacity.
const BACKDROP_MASK: u32 = 107_270;
/// The backdrop's style: full size, under [`BACKDROP_MASK`].
const BACKDROP: u32 = 0x4000 | STYLE_FULL_RES;

/// One picture: a cape in a row, or behind a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Cape {
    tabard: GuildTabard,
    backdrop: bool,
}

impl Cape {
    pub(super) const fn row(tabard: GuildTabard) -> Self {
        Self {
            tabard,
            backdrop: false,
        }
    }

    pub(super) const fn backdrop(tabard: GuildTabard) -> Self {
        Self {
            tabard,
            backdrop: true,
        }
    }

    const fn style(self) -> u32 {
        if self.backdrop { BACKDROP } else { 0 }
    }

    const fn team(self) -> TeamTabard {
        TeamTabard {
            colour: 0,
            tabard: Some(self.tabard),
        }
    }

    /// The picture's image id.
    pub(super) fn key(self) -> u32 {
        self.team().ui_key(self.style())
    }

    /// The picture, its files through `load`; `None` when one is missing.
    fn build(self, mut load: impl FnMut(u32) -> Option<EmblemImage>) -> Option<UiImage> {
        let cloth = self.team().render_with(self.style(), &mut load)?;
        let mut image = portrait(&cloth);
        if self.backdrop {
            dim(&mut image, &portrait(&load(BACKDROP_MASK)?));
        }
        Some(UiImage {
            file_id: self.key(),
            width: image.width,
            height: image.height,
            rgba: image.pixels.into(),
        })
    }
}

/// `v` times `to` over `from`, rounded down.
fn part(v: u32, to: u32, from: u32) -> u64 {
    u64::from(v)
        .saturating_mul(u64::from(to))
        .checked_div(u64::from(from))
        .unwrap_or(0)
}

/// Multiplies `image`'s colour and opacity by `mask`'s, stretched over it.
fn dim(image: &mut EmblemImage, mask: &EmblemImage) {
    let (w, h) = (image.width.max(1), image.height.max(1));
    let texels = image.pixels.as_chunks_mut::<4>().0;
    for ((y, x), texel) in (0..h).flat_map(|y| (0..w).map(move |x| (y, x))).zip(texels) {
        let at = part(y, mask.height, h)
            .saturating_mul(u64::from(mask.width))
            .saturating_add(part(x, mask.width, w));
        let by = usize::try_from(at)
            .ok()
            .and_then(|at| mask.pixels.as_chunks::<4>().0.get(at))
            .copied()
            .unwrap_or_default();
        for (c, m) in texel.iter_mut().zip(by) {
            let shade = part((*c).into(), m.into(), 255);
            *c = u8::try_from(shade).unwrap_or(u8::MAX);
        }
    }
}

/// The thread's ends.
#[derive(Debug)]
struct Worker {
    jobs: Sender<Cape>,
    done: Receiver<(u32, Option<UiImage>)>,
}

/// The pictures the window shows.
#[derive(Debug, Default)]
pub(super) struct Capes {
    wanted: Vec<Cape>,
    /// Built, by image id.
    held: BTreeSet<u32>,
    /// Asked of the thread, or given up on until the window opens again.
    asked: BTreeSet<u32>,
    worker: Option<Worker>,
}

impl Capes {
    /// The pictures shown from now on.
    pub(super) fn want(&mut self, capes: Vec<Cape>) {
        self.wanted = capes;
    }

    /// The window closed: the thread ends, the pictures stay for the next
    /// opening.
    pub(super) fn rest(&mut self) {
        self.worker = None;
        self.asked.clear();
    }

    /// Stages the pictures the thread has built, asks for the missing ones and
    /// drops those no longer shown. A still picture builds them here.
    pub(super) fn step(&mut self, res: &mut Resources) {
        let keys: BTreeSet<u32> = self.wanted.iter().map(|c| c.key()).collect();
        for gone in self.held.difference(&keys) {
            res.drop_image(*gone);
        }
        self.held.retain(|k| keys.contains(k));
        while let Some(w) = &self.worker {
            match w.done.try_recv() {
                Ok((key, image)) => {
                    // One the guild no longer wears is not staged.
                    if let Some(image) = image.filter(|_| keys.contains(&key)) {
                        res.stage_image(std::sync::Arc::new(image));
                        self.held.insert(key);
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.worker = None,
            }
        }
        self.asked.retain(|k| keys.contains(k));
        for cape in std::mem::take(&mut self.wanted) {
            let key = cape.key();
            // The texture packs changed: the picture was forgotten with the
            // archive's own.
            if !res.image_known(key) {
                if self.held.remove(&key) {
                    self.asked.remove(&key);
                }
                if self.asked.insert(key) {
                    self.build(res, cape);
                }
            }
            self.wanted.push(cape);
        }
    }

    fn build(&mut self, res: &mut Resources, cape: Cape) {
        if res.budgeted() {
            let worker = self.worker.take().or_else(start);
            if let Some(w) = &worker {
                let _ = w.jobs.send(cape);
            }
            self.worker = worker;
        } else if stage(res, cape) {
            self.held.insert(cape.key());
        }
    }
}

/// Builds `cape` from the resources' own art, for a still picture.
pub(super) fn stage(res: &mut Resources, cape: Cape) -> bool {
    let image = cape.build(|file| res.pixels(file).map(|i| emblem(&i)));
    let built = image.is_some();
    if let Some(image) = image {
        res.insert_image(image);
    }
    built
}

fn emblem(image: &UiImage) -> EmblemImage {
    EmblemImage {
        width: image.width,
        height: image.height,
        pixels: image.rgba.to_vec(),
    }
}

/// The thread, over the game's art.
fn start() -> Option<Worker> {
    let dat = eden_base::profile::game_dat();
    start_over(move || {
        let mut art = UiArt::open_game(None, dat.as_deref()).ok()?;
        Some(move |file| art.image(file).ok().map(|i| emblem(&i)))
    })
}

/// A thread that builds each cape sent to it from the files that `open`'s
/// loader reads; it ends with its [`Worker`].
fn start_over<L: FnMut(u32) -> Option<EmblemImage>>(
    open: impl FnOnce() -> Option<L> + Send + 'static,
) -> Option<Worker> {
    let (jobs, queue) = mpsc::channel::<Cape>();
    let (finished, done) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("guild-capes".to_owned())
        .spawn(move || {
            let Some(mut load) = open() else {
                return;
            };
            while let Ok(cape) = queue.recv() {
                let image = cape.build(&mut load);
                if finished.send((cape.key(), image)).is_err() {
                    return;
                }
            }
        });
    match spawned {
        Ok(_) => Some(Worker { jobs, done }),
        Err(error) => {
            eden_base::report(&format_args!("guild window: no cape thread ({error})"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use eden_ui::game::Resources;

    use super::{BACKDROP_MASK, Cape, Capes, EmblemImage, GuildTabard, UiImage, part, start_over};

    /// The cloth's first background picture.
    const BACKGROUND_SET_0: u32 = 90_043;

    /// A cape is built once and kept; another cape in its place drops it.
    /// The backdrop is the cape under its mask. Catches a picture built again
    /// each frame, an old cape's texture kept for good, and a backdrop as
    /// bright as the row's picture.
    #[test]
    fn a_cape_is_built_once_and_dropped_when_it_changes() {
        eden_client::tabard::use_test_emblems();
        let mut res = eden_ui::game::test_support::resources();
        for (file_id, rgba) in [(BACKGROUND_SET_0, [200; 4]), (BACKDROP_MASK, [128; 4])] {
            res.insert_image(UiImage {
                file_id,
                width: 256,
                height: 128,
                rgba: std::sync::Arc::from(rgba.repeat(256 * 128)),
            });
        }
        let tabard = |pattern_colour| GuildTabard {
            pattern_colour,
            ..GuildTabard::default()
        };
        let (row, back) = (Cape::row(tabard(1)), Cape::backdrop(tabard(1)));
        let mut capes = Capes::default();
        capes.want(vec![row, back]);
        capes.step(&mut res);
        let small = res.pixels(row.key()).expect("the row's");
        let large = res.pixels(back.key()).expect("the backdrop");
        assert_eq!((small.width, small.height), (64, 128));
        assert_eq!((large.width, large.height), (128, 256));
        let middle = |i: &UiImage| {
            // The middle texel of the row below the middle.
            let at = i
                .rgba
                .len()
                .midpoint(usize::try_from(i.width * 4).expect("small"));
            <[u8; 4]>::try_from(&i.rgba[at..at + 4]).expect("a texel")
        };
        assert_eq!(
            middle(&large),
            middle(&small).map(|c| u8::try_from(part(c.into(), 128, 255)).expect("a byte"))
        );
        capes.step(&mut res);
        assert!(std::sync::Arc::ptr_eq(
            &small,
            &res.pixels(row.key()).expect("kept")
        ));

        let next = Cape::row(tabard(2));
        capes.want(vec![next]);
        capes.step(&mut res);
        assert!(res.image_known(next.key()));
        assert!(!res.image_known(row.key()) && !res.image_known(back.key()));
    }

    /// Steps until the thread's picture of `cape` is staged; no step may stage
    /// `not`'s.
    fn wait_for(capes: &mut Capes, res: &mut Resources, cape: Cape, not: Option<Cape>) {
        let start = Instant::now();
        while !res.image_known(cape.key()) {
            assert!(start.elapsed() < Duration::from_secs(30), "no picture");
            std::thread::sleep(Duration::from_millis(1));
            capes.step(res);
            assert!(
                not.is_none_or(|c| !res.image_known(c.key())),
                "the old cape"
            );
        }
    }

    /// In the running game the thread's picture arrives, and a guild whose
    /// cape changes while the old one is being built gets the new one only.
    /// Catches a picture that never comes back from the thread and an old one
    /// staged after the change.
    #[test]
    fn a_cape_changed_while_it_is_built_is_not_shown() {
        eden_client::tabard::use_test_emblems();
        let mut res = eden_ui::game::test_support::resources();
        res.set_decode_budget(Some(1));
        let (begun, begins) = mpsc::channel();
        let (go, gate) = mpsc::channel::<()>();
        let mut capes = Capes {
            worker: start_over(move || {
                Some(move |_| {
                    let _ = begun.send(());
                    // Held until the test drops `go`.
                    let _ = gate.recv();
                    Some(EmblemImage {
                        width: 256,
                        height: 128,
                        pixels: [200; 4].repeat(256 * 128),
                    })
                })
            }),
            ..Capes::default()
        };
        let cape = |pattern_colour| {
            Cape::row(GuildTabard {
                pattern_colour,
                ..GuildTabard::default()
            })
        };
        let (old, new) = (cape(1), cape(2));
        capes.want(vec![old]);
        capes.step(&mut res);
        begins
            .recv_timeout(Duration::from_secs(30))
            .expect("the old cape is being built");
        capes.want(vec![new]);
        capes.step(&mut res);
        assert!(!res.image_known(new.key()), "still held");
        drop(go);
        // The thread builds in order: the old one is back before the new.
        wait_for(&mut capes, &mut res, new, Some(old));
        // Worn again, it is built again.
        capes.want(vec![new, old]);
        capes.step(&mut res);
        wait_for(&mut capes, &mut res, old, None);
    }
}
