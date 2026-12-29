//! `/cam`, `/camera` in the world (`eden_client::qol::cam_cmd`).
//!
//! `speed` and `distance` write their Options rows, which the camera reads
//! as it reads any Options change; `lock`, `unlock` and `fog` wait here until
//! the map view takes them ([`WorldUi::take_cam_orders`]). Lines are local
//! Global lines; nothing is sent.
//!
//! Eden-original glue; the parse is `eden_client::qol::cam_cmd`'s.

use eden_client::eden_text::EdenText;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::cam_cmd::CamCommand;

use super::super::WorldUi;

/// What `/cam` asked of the map view since it last looked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CamOrders {
    /// `unlock` (`true`) or `lock`: the free camera on or off.
    pub free_camera: Option<bool>,
    /// `fog on` (`true`) or `fog off`.
    pub fog: Option<bool>,
}

impl WorldUi {
    /// Runs one `/cam` line.
    pub(super) fn cmd_cam(&mut self, command: CamCommand) {
        match command {
            CamCommand::Lock => self.cam.free_camera = Some(false),
            CamCommand::Unlock => {
                self.cam.free_camera = Some(true);
                self.cmd_line(EdenText::CmdCamUnlocked);
            }
            CamCommand::Fog(on) => self.cam.fog = Some(on),
            CamCommand::Speed(set) => {
                self.cam_value(EdenPref::FreeCamSpeed, set, EdenText::CmdCamSpeed);
            }
            CamCommand::Distance(set) => {
                self.cam_value(EdenPref::CameraMaxDistance, set, EdenText::CmdCamDistance);
            }
            CamCommand::Syntax => {
                for line in [
                    EdenText::CmdCamSyntaxLock,
                    EdenText::CmdCamSyntaxFog,
                    EdenText::CmdCamSyntaxSpeed,
                    EdenText::CmdCamSyntaxDistance,
                ] {
                    self.cmd_line(line);
                }
            }
        }
    }

    /// `speed` / `distance`: the row set when a value came, then its value
    /// reported either way.
    fn cam_value(&mut self, pref: EdenPref, set: Option<u32>, line: EdenText) {
        let id = PrefId::Eden(pref);
        if let Some(value) = set {
            tracing::info!(?pref, value, "/cam: set");
            self.options.set_pref(id, value);
        }
        let value = self.options.pref(id);
        let language = self.chat_language();
        let text = eden_client::eden_text::resolve(line, Some(value), language);
        self.cmd_text(&text);
    }

    /// The `lock` / `unlock` / `fog` orders typed since the last call.
    pub fn take_cam_orders(&mut self) -> CamOrders {
        std::mem::take(&mut self.cam)
    }
}
