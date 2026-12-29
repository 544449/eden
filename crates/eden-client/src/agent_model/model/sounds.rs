//! A model's sounds: by token, placed on a sequence, ambient.

use super::AgentModel;

/// A sound record's `0x0FA6` name index (`+0`).
const SOUND_NAME_AT: usize = 0;

/// A sound record's token (`+8`), the search key.
const SOUND_TOKEN_AT: usize = 8;

impl AgentModel {
    /// Whether any sequence carries a placed sound
    /// that resolves to a file, or the model has an ambient sound
    /// ([`Self::ambient_sounds`]).
    #[must_use]
    pub fn has_placed_sounds(&self) -> bool {
        self.skeleton().is_some_and(|skeleton| {
            (0..skeleton.sequence_count())
                .any(|sequence| !self.placed_sounds(sequence, i32::MIN, i32::MAX).is_empty())
        }) || !self.ambient_sounds().is_empty()
    }

    /// The model's ambient sounds (`Skeleton::ambient_sounds`: the placed
    /// sounds filed past the last sequence), as [`Self::placed_sounds`]
    /// gives them: the `.dat` file, the model-space position and the play's
    /// radius word. The client starts each, looping, when the instance is
    /// created.
    #[must_use]
    pub fn ambient_sounds(&self) -> Vec<(u32, [f32; 3], f32)> {
        let Some(skeleton) = self.skeleton() else {
            return Vec::new();
        };
        skeleton
            .ambient_sounds()
            .into_iter()
            .filter_map(|s| Some((self.sound_file(s.name)?, s.position, s.param)))
            .collect()
    }

    /// The model's sounds for `token`:
    /// the skeleton's sound records
    /// (`Skeleton::sound_extras`) binary-searched for the first with
    /// `token`, then every consecutive one with it, each resolved through
    /// the `0x0FA6` table to a `.dat` file id. Empty without a skeleton or
    /// a match; an entry that names no file is skipped (assumed: the client
    /// plays its string as is).
    #[must_use]
    pub fn sounds(&self, token: u32) -> Vec<u32> {
        use eden_assets::animation::sounds::SOUND_EXTRA_LEN;
        let Some(skeleton) = self.skeleton() else {
            return Vec::new();
        };
        let word = |record: &[u8], at: usize| {
            record
                .get(at..at.saturating_add(4))
                .and_then(|b| b.try_into().ok())
                .map_or(0, u32::from_le_bytes)
        };
        let records: Vec<&[u8]> = skeleton
            .sound_extras()
            .as_chunks::<SOUND_EXTRA_LEN>()
            .0
            .iter()
            .map(<[u8; SOUND_EXTRA_LEN]>::as_slice)
            .collect();
        // The client's lower bound on the token (`+8`).
        let first = records.partition_point(|r| word(r, SOUND_TOKEN_AT) < token);
        records
            .get(first..)
            .unwrap_or_default()
            .iter()
            .take_while(|r| word(r, SOUND_TOKEN_AT) == token)
            .filter_map(|r| self.sound_file(word(r, SOUND_NAME_AT)))
            .collect()
    }

    /// The model's sound windows `(from, to, seq)`:
    /// the placed sounds of `sequence` timed in `[from,
    /// to)` (`Skeleton::placed_sounds`), each with its `.dat` file through
    /// the `0x0FA6` table (a name that is not a file is skipped, as in
    /// [`Self::sounds`]), its model-space position and the fourth play
    /// argument.
    #[must_use]
    pub fn placed_sounds(&self, sequence: u32, from: i32, to: i32) -> Vec<(u32, [f32; 3], f32)> {
        let Some(skeleton) = self.skeleton() else {
            return Vec::new();
        };
        skeleton
            .placed_sounds(sequence, from, to)
            .into_iter()
            .filter_map(|s| Some((self.sound_file(s.name)?, s.position, s.param)))
            .collect()
    }

    /// The `.dat` file of the `0x0FA6` table's entry `name`, if it names one.
    fn sound_file(&self, name: u32) -> Option<u32> {
        let name = usize::try_from(name).ok()?;
        self.sound_files.get(name).copied().flatten()
    }
}
