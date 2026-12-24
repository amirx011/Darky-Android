use crate::*;

impl Drop for App {
    fn drop(&mut self) {
        self.flush_save();
        if !self.tabs.is_empty() {
            self.save_session();
        }
        self.pty.close_all();
    }
}
