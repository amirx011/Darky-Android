//! Opt-in, text-only CLIPRDR backend gated by clipboard policy and app
//! foreground state.

use std::sync::{Arc, Mutex};

use darky_core::snippets::RdpClipboardPolicy;
use ironrdp_cliprdr::backend::{ClipboardMessage, CliprdrBackend, CliprdrBackendFactory};
use ironrdp_cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardGeneralCapabilityFlags, FileContentsRequest,
    FileContentsResponse, FormatDataRequest, FormatDataResponse, LockDataId,
};
use ironrdp_core::{impl_as_any, IntoOwned as _};

/// Maximum clipboard text accepted from the remote host (bytes of data).
pub const MAX_CLIPBOARD_TEXT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
struct ClipboardState {
    enabled: bool,
    foreground: bool,
    local_text: Option<String>,
    remote_text: Option<String>,
}

/// Policy + local/remote text state shared between the UI and the CLIPRDR
/// backend/session thread.
#[derive(Clone, Debug)]
pub struct ClipboardShared {
    inner: Arc<Mutex<ClipboardState>>,
}

impl ClipboardShared {
    pub fn new(policy: RdpClipboardPolicy, foreground: bool) -> Self {
        Self {
            inner: Arc::new(Mutex::new(ClipboardState {
                enabled: policy.enabled(),
                foreground,
                local_text: None,
                remote_text: None,
            })),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ClipboardState> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Clipboard redirection is only active when the host opted in **and**
    /// Darky is currently in the foreground.
    pub fn allowed(&self) -> bool {
        let state = self.lock();
        state.enabled && state.foreground
    }

    pub fn is_enabled(&self) -> bool {
        self.lock().enabled
    }

    pub fn set_foreground(&self, foreground: bool) {
        let mut state = self.lock();
        state.foreground = foreground;
        if !foreground {
            state.local_text = None;
            state.remote_text = None;
        }
    }

    pub fn set_local_text(&self, text: String) {
        let mut state = self.lock();
        if state.enabled && state.foreground {
            state.local_text = Some(text);
        }
    }

    pub fn local_text_snapshot(&self) -> Option<String> {
        let state = self.lock();
        if state.enabled && state.foreground {
            state.local_text.clone()
        } else {
            None
        }
    }

    pub fn take_local_text(&self) -> Option<String> {
        let mut state = self.lock();
        if state.enabled && state.foreground {
            state.local_text.take()
        } else {
            None
        }
    }

    pub fn store_remote_text(&self, text: String) {
        let mut state = self.lock();
        if state.enabled && state.foreground {
            state.remote_text = Some(text);
        }
    }

    pub fn take_remote_text(&self) -> Option<String> {
        let mut state = self.lock();
        if state.enabled && state.foreground {
            state.remote_text.take()
        } else {
            None
        }
    }
}

pub type ClipboardOutbox = Arc<Mutex<Vec<ClipboardMessage>>>;

pub fn new_outbox() -> ClipboardOutbox {
    Arc::new(Mutex::new(Vec::new()))
}

/// Text-only CLIPRDR backend for Darky.
///
/// It advertises only `CF_UNICODETEXT` and queues protocol actions on the
/// shared outbox for the session loop to submit through `CliprdrClient`.
#[derive(Debug)]
pub struct TextClipboardBackend {
    shared: ClipboardShared,
    outbox: ClipboardOutbox,
    temp_dir: String,
    capabilities: ClipboardGeneralCapabilityFlags,
    requested_text: bool,
    remote_formats: Vec<ClipboardFormat>,
}

impl TextClipboardBackend {
    pub fn new(shared: ClipboardShared, outbox: ClipboardOutbox, temp_dir: impl Into<String>) -> Self {
        Self {
            shared,
            outbox,
            temp_dir: temp_dir.into(),
            capabilities: ClipboardGeneralCapabilityFlags::empty(),
            requested_text: false,
            remote_formats: Vec::new(),
        }
    }

    fn push(&self, message: ClipboardMessage) {
        let mut outbox = self
            .outbox
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        outbox.push(message);
    }

    pub fn negotiated_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        self.capabilities
    }

    pub fn remote_formats(&self) -> &[ClipboardFormat] {
        &self.remote_formats
    }
}

impl_as_any!(TextClipboardBackend);

impl CliprdrBackend for TextClipboardBackend {
    fn temporary_directory(&self) -> &str {
        &self.temp_dir
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        self.capabilities
    }

    fn on_ready(&mut self) {}

    fn on_request_format_list(&mut self) {
        // Even when clipboard content is unavailable or gated off, sending an
        // (empty) format list completes CLIPRDR initialization.
        let formats = if self.shared.allowed() && self.shared.local_text_snapshot().is_some() {
            vec![ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]
        } else {
            Vec::new()
        };
        self.push(ClipboardMessage::SendInitiateCopy(formats));
    }

    fn on_process_negotiated_capabilities(&mut self, capabilities: ClipboardGeneralCapabilityFlags) {
        self.capabilities = capabilities;
    }

    fn on_remote_copy(&mut self, available_formats: &[ClipboardFormat]) {
        self.remote_formats = available_formats.to_vec();
        if !self.shared.allowed() {
            return;
        }
        let has_text = available_formats
            .iter()
            .any(|format| format.id == ClipboardFormatId::CF_UNICODETEXT);
        if has_text {
            self.requested_text = true;
            self.push(ClipboardMessage::SendInitiatePaste(ClipboardFormatId::CF_UNICODETEXT));
        }
    }

    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        let response = if request.format == ClipboardFormatId::CF_UNICODETEXT {
            match self.shared.local_text_snapshot() {
                Some(text) => FormatDataResponse::new_unicode_string(&text).into_owned(),
                None => FormatDataResponse::new_error().into_owned(),
            }
        } else {
            FormatDataResponse::new_error().into_owned()
        };
        self.push(ClipboardMessage::SendFormatData(response));
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        let requested = self.requested_text;
        self.requested_text = false;
        if !requested || response.is_error() || !self.shared.allowed() {
            return;
        }
        if response.data().len() > MAX_CLIPBOARD_TEXT_BYTES {
            return;
        }
        if let Ok(text) = response.to_unicode_string() {
            if !text.is_empty() {
                self.shared.store_remote_text(text);
            }
        }
    }

    fn on_file_contents_request(&mut self, _request: FileContentsRequest) {}

    fn on_file_contents_response(&mut self, _response: FileContentsResponse<'_>) {}

    fn on_lock(&mut self, _data_id: LockDataId) {}

    fn on_unlock(&mut self, _data_id: LockDataId) {}
}

/// Builds fresh text clipboard backends for each connection/reconnect.
#[derive(Clone, Debug)]
pub struct TextClipboardFactory {
    shared: ClipboardShared,
    outbox: ClipboardOutbox,
    temp_dir: String,
}

impl TextClipboardFactory {
    pub fn new(shared: ClipboardShared, outbox: ClipboardOutbox, temp_dir: impl Into<String>) -> Self {
        Self {
            shared,
            outbox,
            temp_dir: temp_dir.into(),
        }
    }
}

impl CliprdrBackendFactory for TextClipboardFactory {
    fn build_cliprdr_backend(&self) -> Box<dyn CliprdrBackend> {
        Box::new(TextClipboardBackend::new(
            self.shared.clone(),
            self.outbox.clone(),
            self.temp_dir.clone(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take_outbox(outbox: &ClipboardOutbox) -> Vec<ClipboardMessage> {
        std::mem::take(
            &mut *outbox
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }

    fn backend(policy: RdpClipboardPolicy, foreground: bool) -> (TextClipboardBackend, ClipboardShared, ClipboardOutbox) {
        let shared = ClipboardShared::new(policy, foreground);
        let outbox = new_outbox();
        let backend = TextClipboardBackend::new(shared.clone(), outbox.clone(), "/tmp");
        (backend, shared, outbox)
    }

    #[test]
    fn clipboard_gate_requires_opt_in_and_foreground() {
        let disabled = ClipboardShared::new(RdpClipboardPolicy::Disabled, true);
        assert!(!disabled.allowed());
        disabled.set_local_text("secret".into());
        assert_eq!(disabled.local_text_snapshot(), None);
        disabled.store_remote_text("remote".into());
        assert_eq!(disabled.take_remote_text(), None);

        let enabled = ClipboardShared::new(RdpClipboardPolicy::Enabled, false);
        assert!(!enabled.allowed());
        enabled.set_local_text("secret".into());
        enabled.store_remote_text("remote".into());
        assert_eq!(enabled.take_remote_text(), None);

        enabled.set_foreground(true);
        assert!(enabled.allowed());
        enabled.set_local_text("local".into());
        assert_eq!(enabled.take_local_text(), Some("local".into()));
        enabled.store_remote_text("remote".into());
        assert_eq!(enabled.take_remote_text(), Some("remote".into()));

        // Going to the background drops undelivered remote clipboard data.
        enabled.store_remote_text("pending".into());
        enabled.set_foreground(false);
        assert_eq!(enabled.take_remote_text(), None);
    }

    #[test]
    fn remote_copy_only_requests_text_when_allowed() {
        let (mut blocked, shared, outbox) = backend(RdpClipboardPolicy::Enabled, false);
        blocked.on_remote_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]);
        assert!(take_outbox(&outbox).is_empty());

        let policy_off = ClipboardShared::new(RdpClipboardPolicy::Disabled, true);
        let outbox_off = new_outbox();
        let mut off = TextClipboardBackend::new(policy_off, outbox_off.clone(), "/tmp");
        off.on_remote_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]);
        assert!(take_outbox(&outbox_off).is_empty());

        shared.set_foreground(true);
        blocked.on_remote_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]);
        let queued = take_outbox(&outbox);
        assert_eq!(queued.len(), 1);
        assert!(matches!(
            queued[0],
            ClipboardMessage::SendInitiatePaste(id) if id == ClipboardFormatId::CF_UNICODETEXT
        ));
    }

    #[test]
    fn format_data_request_only_serves_text_when_allowed() {
        let (mut backend, shared, outbox) = backend(RdpClipboardPolicy::Enabled, true);
        shared.set_local_text("hello".into());
        backend.on_format_data_request(FormatDataRequest {
            format: ClipboardFormatId::CF_UNICODETEXT,
        });
        let queued = take_outbox(&outbox);
        assert_eq!(queued.len(), 1);
        match &queued[0] {
            ClipboardMessage::SendFormatData(response) => {
                assert_eq!(response.to_unicode_string().unwrap(), "hello");
            }
            other => panic!("unexpected clipboard message: {other:?}"),
        }

        // Non-text formats are refused.
        backend.on_format_data_request(FormatDataRequest {
            format: ClipboardFormatId::CF_DIB,
        });
        let queued = take_outbox(&outbox);
        match &queued[0] {
            ClipboardMessage::SendFormatData(response) => assert!(response.is_error()),
            other => panic!("unexpected clipboard message: {other:?}"),
        }

        // Backgrounded clients refuse data even if local text is available.
        shared.set_local_text("secret".into());
        shared.set_foreground(false);
        backend.on_format_data_request(FormatDataRequest {
            format: ClipboardFormatId::CF_UNICODETEXT,
        });
        let queued = take_outbox(&outbox);
        match &queued[0] {
            ClipboardMessage::SendFormatData(response) => assert!(response.is_error()),
            other => panic!("unexpected clipboard message: {other:?}"),
        }
    }

    #[test]
    fn consecutive_format_data_requests_reuse_text_and_foreground_reset_clears_it() {
        let (mut backend, shared, outbox) = backend(RdpClipboardPolicy::Enabled, true);
        shared.set_local_text("repeatable".into());
        for _ in 0..2 {
            backend.on_format_data_request(FormatDataRequest {
                format: ClipboardFormatId::CF_UNICODETEXT,
            });
            let queued = take_outbox(&outbox);
            assert_eq!(queued.len(), 1);
            match &queued[0] {
                ClipboardMessage::SendFormatData(response) => {
                    assert_eq!(response.to_unicode_string().unwrap(), "repeatable");
                }
                other => panic!("unexpected clipboard message: {other:?}"),
            }
        }
        shared.set_foreground(false);
        shared.set_foreground(true);
        assert_eq!(shared.local_text_snapshot(), None);
    }

    #[test]
    fn remote_text_is_stored_only_when_allowed_and_requested() {
        let (mut backend, shared, _outbox) = backend(RdpClipboardPolicy::Enabled, true);
        let response = FormatDataResponse::new_unicode_string("from remote");
        // Not requested yet -> ignored.
        backend.on_format_data_response(response);
        assert_eq!(shared.take_remote_text(), None);

        backend.on_remote_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]);
        let response = FormatDataResponse::new_unicode_string("from remote");
        backend.on_format_data_response(response);
        assert_eq!(shared.take_remote_text(), Some("from remote".into()));

        // Error responses are ignored.
        backend.on_remote_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]);
        backend.on_format_data_response(FormatDataResponse::new_error());
        assert_eq!(shared.take_remote_text(), None);

        // Backgrounded clients ignore remote data.
        shared.set_foreground(false);
        backend.on_remote_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]);
        backend.on_format_data_response(FormatDataResponse::new_unicode_string("secret"));
        assert_eq!(shared.take_remote_text(), None);
    }

    #[test]
    fn format_list_advertises_text_only_when_allowed_and_available() {
        let (mut backend, shared, outbox) = backend(RdpClipboardPolicy::Enabled, true);
        backend.on_request_format_list();
        let queued = take_outbox(&outbox);
        assert!(matches!(&queued[0], ClipboardMessage::SendInitiateCopy(formats) if formats.is_empty()));

        shared.set_local_text("clip".into());
        backend.on_request_format_list();
        let queued = take_outbox(&outbox);
        match &queued[0] {
            ClipboardMessage::SendInitiateCopy(formats) => {
                assert_eq!(formats.len(), 1);
                assert_eq!(formats[0].id, ClipboardFormatId::CF_UNICODETEXT);
            }
            other => panic!("unexpected clipboard message: {other:?}"),
        }
    }
}
