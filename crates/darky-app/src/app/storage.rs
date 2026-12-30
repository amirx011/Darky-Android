use crate::*;

impl App {
    /// True while the startup shared-storage prompt is waiting for a choice.
    /// The blocking guest-setup modal takes precedence if both are pending.
    pub(crate) fn storage_prompt_blocking(&self) -> bool {
        let prompt = self.ui.android_storage_prompt;
        #[cfg(target_os = "android")]
        {
            prompt && !crate::android::guest_setup_modal_active()
        }
        #[cfg(not(target_os = "android"))]
        {
            prompt
        }
    }

    /// Decide the initial shared-storage state once per launch. On Android 11+
    /// a missing All files permission opens the modal prompt and defers the
    /// initial shell until the user grants access or chooses limited mode.
    #[cfg(target_os = "android")]
    pub(crate) fn sync_android_storage_startup(&mut self) {
        if self.ui.android_storage_checked {
            return;
        }
        self.ui.android_storage_checked = true;
        crate::android::refresh_storage_access_state();
        let granted = crate::android::storage_access_granted();
        if !granted && crate::android::storage_prompt_required() {
            self.ui.android_storage_prompt = true;
            self.ui.android_storage_limited = false;
            self.ui.preedit.clear();
            self.request_redraw();
        } else {
            self.ui.android_storage_prompt = false;
            self.ui.android_storage_limited = !granted;
            if !granted {
                self.request_redraw();
            }
        }
    }

    /// React to a permission refresh from `DarkyActivity.onResume` or
    /// `onRequestPermissionsResult`. Existing tabs are left untouched.
    #[cfg(target_os = "android")]
    pub(crate) fn handle_android_storage_state_changed(&mut self) {
        if !self.ui.android_storage_checked {
            self.sync_android_storage_startup();
            return;
        }
        let granted = crate::android::storage_access_granted();
        if granted {
            let was_prompt = self.ui.android_storage_prompt;
            let was_limited = self.ui.android_storage_limited;
            self.ui.android_storage_prompt = false;
            self.ui.android_storage_limited = false;
            crate::android::ensure_android_storage_aliases_current();
            if was_prompt || was_limited {
                let msg = messages(self.lang);
                self.show_toast(msg.android_storage_granted, false);
            }
            if !self.background_suspended() {
                self.ensure_initial_tab();
            }
        } else if self.ui.android_storage_prompt {
            // Returned from Settings without granting; keep the prompt open.
        } else {
            let was_limited = self.ui.android_storage_limited;
            self.ui.android_storage_limited = true;
            if !was_limited && !self.background_suspended() {
                let msg = messages(self.lang);
                self.show_toast(msg.android_storage_limited_notice, true);
            }
        }
        self.request_redraw();
    }

    /// Open Android's All files access settings while keeping the startup
    /// prompt visible until the resume callback reports the result.
    pub(crate) fn request_android_storage_grant(&mut self) {
        #[cfg(target_os = "android")]
        crate::android::request_storage_access_settings();
        self.request_redraw();
    }

    /// Continue without shared storage: close the prompt, remember limited
    /// mode for this launch, and start the deferred shell in `/root`.
    pub(crate) fn decline_android_storage(&mut self) {
        if !self.ui.android_storage_prompt {
            return;
        }
        self.ui.android_storage_prompt = false;
        self.ui.android_storage_checked = true;
        self.ui.android_storage_limited = true;
        let msg = messages(self.lang);
        self.show_toast(msg.android_storage_limited_notice, true);
        if !self.background_suspended() {
            self.ensure_initial_tab();
        }
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decline_storage_dismisses_prompt_and_enters_limited_mode() {
        let mut app = App::new_for_test();
        assert!(!app.storage_prompt_blocking());

        app.ui.android_storage_prompt = true;
        assert!(app.storage_prompt_blocking());

        // Opening settings keeps the prompt pending until the resume callback.
        app.request_android_storage_grant();
        assert!(app.ui.android_storage_prompt);

        app.decline_android_storage();
        assert!(!app.ui.android_storage_prompt);
        assert!(app.ui.android_storage_checked);
        assert!(app.ui.android_storage_limited);
        assert!(!app.storage_prompt_blocking());
        let msg = messages(app.lang);
        assert_eq!(
            app.ui.toast.as_ref(),
            Some(&(msg.android_storage_limited_notice.to_string(), true))
        );

        // Declining again is a no-op and does not replay the toast.
        app.ui.toast = None;
        app.decline_android_storage();
        assert!(app.ui.toast.is_none());
        assert!(app.ui.android_storage_limited);
    }
}
