use crate::*;

impl Drop for App {
    fn drop(&mut self) {
        self.flush_save();
        if !self.tabs.is_empty() {
            self.save_session();
        }
        for tab in &mut self.tabs {
            crate::app::rdp::close_rdp_tab_state(&mut tab.rdp);
        }
        self.pty.close_all();
        crate::display::stop();
    }
}
