use crate::*;

/// Result of the final step when Android's Back button is not dismissed by
/// an open overlay.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrowserBackStep {
    CloseKeyboard,
    ClearSelection,
    Exit,
}

/// Back dismisses one layer at a time: the soft keyboard first, then any
/// text selection, and only then leaves the task.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn browser_back_step(mobile_keyboard: bool, has_selection: bool) -> BrowserBackStep {
    if mobile_keyboard {
        BrowserBackStep::CloseKeyboard
    } else if has_selection {
        BrowserBackStep::ClearSelection
    } else {
        BrowserBackStep::Exit
    }
}

impl App {
    pub(crate) fn set_soft_keyboard(&mut self, show: bool) {
        #[cfg(target_os = "android")]
        {
            if show {
                crate::android::show_soft_keyboard();
            } else {
                crate::android::hide_soft_keyboard();
            }
            log::info!(
                "soft keyboard show={show} document={:?}",
                crate::android::content_rect()
            );
        }
        self.ui.mobile_keyboard = show;
        self.ui.ime_request_grace_until = Some(Instant::now() + Duration::from_millis(350));
        self.request_redraw();
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn browser_back_final_step(&mut self) {
        let has_selection = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.selection.is_some());
        match browser_back_step(self.ui.mobile_keyboard, has_selection) {
            BrowserBackStep::CloseKeyboard => self.set_soft_keyboard(false),
            BrowserBackStep::ClearSelection => {
                self.clear_active_selection();
                self.request_redraw();
            }
            BrowserBackStep::Exit => {
                self.flush_save();
                self.save_session();
                #[cfg(target_os = "android")]
                crate::android::move_task_to_back();
            }
        }
    }
}

mod hit_actions;
mod ime;
mod keyboard;
mod pointer;
mod touch;

#[cfg(test)]
mod tests;
