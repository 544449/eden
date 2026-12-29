#![no_main]

use eden_assets::forms::{FormsError, FormsFile, MAX_FORMS_LEN, locks};
use libfuzzer_sys::fuzz_target;

// The UI forms file (the archive fileId 96337): the client's INI reader and
// The form load's field reads. A text grammar with quoting, comments and
// merge-on-repeat, so the interesting surface is the state machine, not a
// length field.
//
// Properties beyond "never panics":
//
//   1. an input over `MAX_FORMS_LEN` is refused as `TooLarge`, and nothing
//      else is;
//   2. a parse never invents a name: every form and control name is a
//      substring of the input (the reader copies, never synthesises), and no
//      two forms, or two controls of one form, share a name (a case-insensitive compare merge);
//   3. lock bits stay inside the eleven the letter switch can set;
//   4. the parse is deterministic, and `form`/`control` find what `forms`
//      and `controls` hold.
fuzz_target!(|data: &[u8]| {
    let file = match FormsFile::parse(data) {
        Ok(file) => file,
        Err(FormsError::TooLarge { len }) => {
            assert!(len > MAX_FORMS_LEN && len == data.len());
            return;
        }
        Err(_) => {
            assert!(data.len() <= MAX_FORMS_LEN);
            return;
        }
    };
    assert!(data.len() <= MAX_FORMS_LEN);

    let all = locks::BOTTOM
        | locks::LEFT
        | locks::RIGHT
        | locks::TOP
        | locks::SCREEN
        | locks::H_CENTRE
        | locks::V_CENTRE
        | locks::BOTTOM_SAFE
        | locks::LEFT_SAFE
        | locks::RIGHT_SAFE
        | locks::TOP_SAFE;
    let contains = |name: &str| {
        data.windows(name.len().max(1))
            .any(|w| w == name.as_bytes())
    };

    for (i, form) in file.forms.iter().enumerate() {
        assert!(form.name.is_empty() || contains(&form.name));
        assert!(
            file.forms[..i]
                .iter()
                .all(|f| !f.name.eq_ignore_ascii_case(&form.name))
        );
        assert!(std::ptr::eq(file.form(&form.name).unwrap(), form));
        for (j, c) in form.controls.iter().enumerate() {
            assert!(!c.name.is_empty() && contains(&c.name));
            assert!(!c.name.eq_ignore_ascii_case("DefSize"));
            assert!(!c.name.eq_ignore_ascii_case("ScaleMode"));
            assert_eq!(c.locks & !all, 0);
            assert!(
                form.controls[..j]
                    .iter()
                    .all(|d| !d.name.eq_ignore_ascii_case(&c.name))
            );
            assert!(std::ptr::eq(form.control(&c.name).unwrap(), c));
        }
    }
    assert_eq!(FormsFile::parse(data).as_ref(), Ok(&file));
});
