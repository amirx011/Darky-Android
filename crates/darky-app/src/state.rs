use crate::*;

#[derive(Clone, Copy)]
pub(crate) struct PaletteCmd {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    pub(crate) group: &'static str,
}

pub(crate) struct Gpu {
    pub(crate) _instance: wgpu::Instance,
    pub(crate) surface: wgpu::Surface<'static>,
    pub(crate) adapter: wgpu::Adapter,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) config: wgpu::SurfaceConfiguration,
    pub(crate) transparent: bool,
}

/// Decoded background PNG waiting for its first GPU upload. `pixels` is
/// dropped after upload so the texture does not stay duplicated in RAM.
pub(crate) struct BackgroundImage {
    pub(crate) generation: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Option<Vec<u8>>,
}

pub(crate) struct App {
    pub(crate) proxy: EventLoopProxy,
    pub(crate) presets: PresetFile,
    pub(crate) config: Config,
    /// Latest desktop colour-scheme preference; `None` means unknown (dark).
    pub(crate) system_light: Option<bool>,
    pub(crate) appearance: appearance::SystemAppearance,
    pub(crate) lang: Lang,
    pub(crate) ui: UiState,
    pub(crate) measure: MeasureCache,
    pub(crate) scene: Scene,
    pub(crate) pty: Arc<PtyManager>,
    pub(crate) pty_queues: BTreeMap<usize, PtyQueueRef>,
    pub(crate) starship_install_slot: StarshipInstallSlot,
    pub(crate) starship_installing: bool,
    pub(crate) shell_install_slot: ShellInstallSlot,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    pub(crate) next_tab_id: usize,
    pub(crate) window: Option<Arc<dyn Window>>,
    pub(crate) window_id: Option<WindowId>,
    pub(crate) gpu: Option<Gpu>,
    pub(crate) renderer: Option<Renderer>,
    pub(crate) logos: Vec<Image>,
    pub(crate) window_icon_sources: icons::WindowIconSources,
    pub(crate) window_icon_palette: Option<([u8; 3], [u8; 3])>,
    pub(crate) window_icon_generation: u64,
    pub(crate) clipboard: Option<Clipboard>,
    /// XTerm PRIMARY selection kept in-process for OSC 52 `p`/`s` targets.
    pub(crate) virtual_primary: String,
    /// XTerm cut buffers 0..7 for OSC 52 numeric targets.
    pub(crate) cut_buffers: [String; 8],
    /// Latest MIME clipboard payloads written via Kitty OSC 5522.
    pub(crate) mime_clipboard: BTreeMap<String, Vec<u8>>,
    pub(crate) pending_clipboard_read: Option<PendingClipboardRead>,
    /// Credential prompt for launching an RDP session (never persisted).
    pub(crate) rdp_credential: Option<RdpCredentialPrompt>,
    /// TOFU certificate challenges queued by background RDP sessions.
    pub(crate) rdp_tofu_requests: RdpTofuQueue,
    /// Kitty OSC 99 notification id -> (originating tab id, report click via OSC 99).
    pub(crate) notification_tabs: BTreeMap<String, (usize, bool)>,
    /// Whether the app window currently has focus (used for OSC 99 occasion).
    pub(crate) focused: bool,
    pub(crate) modifiers: ModifiersState,
    pub(crate) save_deadline: Option<Instant>,
    pub(crate) save_dirty: bool,
    pub(crate) session_save_deadline: Option<Instant>,
    pub(crate) session_dirty: bool,
    pub(crate) sync_started: Option<Instant>,
    #[cfg(not(target_os = "android"))]
    pub(crate) next_cwd_poll: Instant,
    pub(crate) last_input: Instant,
    pub(crate) last_drawn_blink_phase: bool,
    pub(crate) toast_until: Option<Instant>,
    pub(crate) selection_drag: bool,
    /// Last `(tab_id, selection, lang)` used to compute the cached selection
    /// metadata actions shown in the mobile selection toolbar.
    pub(crate) selection_extras_key: Option<(usize, Selection, Lang)>,
    /// Cached selection metadata actions (Open URL, Select Output, Share).
    pub(crate) selection_extras: Vec<(String, HitAction)>,
    /// Becomes true once a drag has actually made a range or a double/triple
    /// click selected a word/line, so a single click does not become selection.
    pub(crate) selection_drag_keep: bool,
    pub(crate) selection_handle_drag: Option<SelectionHandle>,
    pub(crate) mouse_button_down: Option<u8>,
    pub(crate) display_buttons_down: u8,
    pub(crate) last_mouse_cell: Option<(usize, usize)>,
    pub(crate) last_click: Option<(Instant, (usize, usize), u8)>,
    pub(crate) last_topbar_click: Option<Instant>,
    pub(crate) last_cols: usize,
    pub(crate) last_rows: usize,
    pub(crate) last_cell_px: (u32, u32),
    pub(crate) last_cell_w: f32,
    pub(crate) last_cell_h: f32,
    /// System-bar bottom inset observed while the IME was hidden (Android).
    #[cfg(target_os = "android")]
    pub(crate) ime_base_bottom: Option<f32>,
    /// Current immersive (fullscreen) state on Android.
    #[cfg(target_os = "android")]
    pub(crate) immersive: bool,
    /// Whether the Android Activity is stopped in the background.
    #[cfg(target_os = "android")]
    pub(crate) suspended_background: bool,
    /// Fractional rows left over from touchpad / smooth wheel scrolling.
    pub(crate) scroll_remainder: f32,
    pub(crate) config_stamp: Option<(SystemTime, u64)>,
    #[cfg(not(target_os = "android"))]
    pub(crate) next_config_poll: Instant,
    // Stage 3 state: panes, search, palette, paste guard.
    pub(crate) split_trees: BTreeMap<usize, SplitNode>,
    pub(crate) next_group_id: usize,
    pub(crate) group_focus: BTreeMap<usize, usize>,
    pub(crate) split_drag: Option<SplitDrag>,
    pub(crate) last_panes: Vec<(usize, Rect)>,
    /// Debounced local-display output size: `(deadline, width, height)`.
    pub(crate) pending_display_output: Option<(Instant, u32, u32)>,
    pub(crate) last_handles: Vec<SplitHandleUi>,
    pub(crate) last_term_area: Rect,
    pub(crate) last_pad: f32,
    pub(crate) search_open: bool,
    pub(crate) search_query: String,
    pub(crate) search_case: bool,
    pub(crate) search_regex: bool,
    pub(crate) search_matches: Vec<SearchMatch>,
    pub(crate) search_current: usize,
    pub(crate) palette_open: bool,
    pub(crate) palette_query: String,
    pub(crate) palette_selected: usize,
    pub(crate) palette_filtered: Vec<PaletteCmd>,
    pub(crate) pending_paste: Option<String>,
    pub(crate) dnd_fetch: Option<AsyncRequestSerial>,
    pub(crate) drop_state: DropState,
    /// Active single-finger touch gesture (Android).
    pub(crate) touch: Option<TouchGesture>,
    /// All currently pressed fingers, tracked for pinch zoom and simultaneous
    /// multi-touch gestures even while the primary gesture is active.
    pub(crate) touches: Vec<TouchContact>,
    /// Active two-finger pinch-to-zoom state.
    pub(crate) pinch: Option<PinchState>,
    /// Editable mobile keybar layout loaded from keybar.properties.
    pub(crate) keybar: KeybarLayout,
    /// Hold-to-repeat key and the instant its next repeat fires.
    pub(crate) keybar_repeat: Option<(MobileKey, Instant)>,
    pub(crate) background: Option<BackgroundImage>,
    /// Last `backgroundImage` path we attempted to load (empty means none),
    /// so `apply_config` does not re-read the PNG on every slider tick.
    pub(crate) background_path: String,
    pub(crate) background_generation: u64,
    pub(crate) profiles: Vec<Profile>,
    pub(crate) broadcast: BroadcastMode,
    pub(crate) zoomed_groups: HashSet<usize>,
    pub(crate) selection_block: bool,
    pub(crate) search_whole_word: bool,
    /// True while the palette overlay is collecting a tab rename.
    pub(crate) palette_rename: bool,
    pub(crate) hints_open: bool,
    pub(crate) hint_matches: Vec<hints::HintMatch>,
    pub(crate) hint_filter: String,
    pub(crate) hint_picked: Option<usize>,
    pub(crate) list_mode: Option<ListMode>,
    pub(crate) list_query: String,
    pub(crate) list_selected: usize,
    pub(crate) list_entries: Vec<ListEntry>,
    pub(crate) hosts_query: String,
    pub(crate) hosts_entries: Vec<HostsEntry>,
    pub(crate) hosts_editor: Option<HostEditor>,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) last_ctrl_tap: Option<Instant>,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) last_alt_tap: Option<Instant>,
    pub(crate) last_shift_tap: Option<Instant>,
    /// Active ZModem relay, if any.
    pub(crate) zmodem: Option<zmodem::ZmodemBridge>,
    /// A ZModem transfer waiting for explicit user confirmation.
    pub(crate) pending_zmodem: Option<PendingZmodem>,
    /// Pending Android file-picker result for a ZModem upload.
    pub(crate) zmodem_pick: Option<ZmodemPick>,
    /// Last pointer icon id sent to Android (avoids repeated JNI calls).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) last_pointer_icon: Option<i32>,
}

impl App {
    pub(crate) fn new(proxy: EventLoopProxy) -> Self {
        let presets = presets();
        let raw = app_config::load_config();
        let config = raw
            .as_deref()
            .map(|raw| Config::from_json(raw, &presets))
            .unwrap_or_else(|| Config::defaults(&presets));
        let system_light = appearance::detect_system_light();
        let appearance = appearance::SystemAppearance::start(Duration::from_millis(1500));
        let lang = detect_lang();
        let keybar = load_keybar_layout();
        let window_icon_sources = icons::WindowIconSources::load();
        let mut logos = Vec::new();
        if let Some(img) = logo_image(
            icons::LOGO_SMALL_ID,
            include_bytes!("../../../assets/icons/48x48.png"),
        ) {
            logos.push(img);
        }
        let window_icon_palette =
            resolve_theme(&presets, &config.theme, &config.mode, system_light)
                .map(|theme| (theme_rgb(&theme.foreground), theme_rgb(&theme.background)));
        let (icon_fg, icon_bg) = window_icon_palette.unwrap_or(([230, 230, 230], [13, 14, 18]));
        logos.extend(window_icon_sources.images(icon_fg, icon_bg, 1));
        let profiles = load_profiles();
        #[cfg(target_os = "android")]
        crate::android::set_event_proxy(proxy.clone());
        Self::assemble(
            proxy,
            presets,
            config,
            system_light,
            appearance,
            lang,
            keybar,
            window_icon_sources,
            window_icon_palette,
            logos,
            profiles,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn assemble(
        proxy: EventLoopProxy,
        presets: PresetFile,
        config: Config,
        system_light: Option<bool>,
        appearance: appearance::SystemAppearance,
        lang: Lang,
        keybar: KeybarLayout,
        window_icon_sources: icons::WindowIconSources,
        window_icon_palette: Option<([u8; 3], [u8; 3])>,
        logos: Vec<Image>,
        profiles: Vec<Profile>,
    ) -> Self {
        let now = Instant::now();
        let config_stamp = config_stamp();
        let save_dirty = false;
        let display_proxy = proxy.clone();
        crate::display::set_wake_callback(Arc::new(move || {
            display_proxy.wake_up();
        }));
        let ui = UiState {
            window_icons: window_icon_sources.availability(),
            settings_sections_open: SettingsSection::DEFAULT_OPEN,
            ..Default::default()
        };
        #[cfg(not(test))]
        let clipboard = Clipboard::new().ok();
        #[cfg(test)]
        let clipboard = None;
        Self {
            proxy,
            presets,
            config,
            system_light,
            appearance,
            lang,
            ui,
            measure: MeasureCache::default(),
            scene: Scene::new(),
            pty: Arc::new(PtyManager::new()),
            pty_queues: BTreeMap::new(),
            starship_install_slot: Arc::new(Mutex::new(None)),
            starship_installing: false,
            shell_install_slot: Arc::new(Mutex::new(None)),
            tabs: Vec::new(),
            active: 0,
            next_tab_id: 0,
            window: None,
            window_id: None,
            gpu: None,
            renderer: None,
            logos,
            window_icon_sources,
            window_icon_palette,
            window_icon_generation: 1,
            clipboard,
            virtual_primary: String::new(),
            cut_buffers: std::array::from_fn(|_| String::new()),
            mime_clipboard: BTreeMap::new(),
            pending_clipboard_read: None,
            rdp_credential: None,
            rdp_tofu_requests: Arc::new(Mutex::new(VecDeque::new())),
            notification_tabs: BTreeMap::new(),
            focused: true,
            modifiers: ModifiersState::empty(),
            save_deadline: if save_dirty {
                Some(now + Duration::from_millis(150))
            } else {
                None
            },
            save_dirty,
            session_save_deadline: None,
            session_dirty: false,
            sync_started: None,
            #[cfg(not(target_os = "android"))]
            next_cwd_poll: now + Duration::from_millis(450),
            last_input: now,
            last_drawn_blink_phase: true,
            toast_until: None,
            selection_drag: false,
            selection_extras_key: None,
            selection_extras: Vec::new(),
            selection_drag_keep: false,
            selection_handle_drag: None,
            mouse_button_down: None,
            display_buttons_down: 0,
            last_mouse_cell: None,
            last_click: None,
            last_topbar_click: None,
            last_cols: 80,
            last_rows: 24,
            last_cell_px: (8, 16),
            last_cell_w: 8.0,
            last_cell_h: 16.0,
            #[cfg(target_os = "android")]
            ime_base_bottom: None,
            #[cfg(target_os = "android")]
            immersive: false,
            #[cfg(target_os = "android")]
            suspended_background: false,
            scroll_remainder: 0.0,
            config_stamp,
            #[cfg(not(target_os = "android"))]
            next_config_poll: now + Duration::from_millis(500),
            split_trees: BTreeMap::new(),
            next_group_id: 1,
            group_focus: BTreeMap::new(),
            split_drag: None,
            last_panes: Vec::new(),
            pending_display_output: None,
            last_handles: Vec::new(),
            last_term_area: Rect::new(0.0, 0.0, 1.0, 1.0),
            last_pad: 0.0,
            search_open: false,
            search_query: String::new(),
            search_case: false,
            search_regex: false,
            search_matches: Vec::new(),
            search_current: 0,
            palette_open: false,
            palette_query: String::new(),
            palette_selected: 0,
            palette_filtered: Vec::new(),
            pending_paste: None,
            dnd_fetch: None,
            drop_state: DropState::default(),
            touch: None,
            touches: Vec::new(),
            pinch: None,
            keybar,
            keybar_repeat: None,
            background: None,
            background_path: String::new(),
            background_generation: 0,
            profiles,
            broadcast: BroadcastMode::Off,
            zoomed_groups: HashSet::new(),
            selection_block: false,
            search_whole_word: false,
            palette_rename: false,
            hints_open: false,
            hint_matches: Vec::new(),
            hint_filter: String::new(),
            hint_picked: None,
            list_mode: None,
            list_query: String::new(),
            list_selected: 0,
            list_entries: Vec::new(),
            hosts_query: String::new(),
            hosts_entries: Vec::new(),
            hosts_editor: None,
            last_ctrl_tap: None,
            last_alt_tap: None,
            last_shift_tap: None,
            zmodem: None,
            pending_zmodem: None,
            zmodem_pick: None,
            last_pointer_icon: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn new_for_test() -> Self {
        let presets = presets();
        let config = Config::defaults(&presets);
        let window_icon_palette = resolve_theme(&presets, &config.theme, &config.mode, Some(false))
            .map(|theme| (theme_rgb(&theme.foreground), theme_rgb(&theme.background)));
        Self::assemble(
            test_event_proxy(),
            presets,
            config,
            Some(false),
            appearance::SystemAppearance::inert(),
            Lang::En,
            KeybarLayout::default_layout(),
            icons::WindowIconSources::default(),
            window_icon_palette,
            Vec::new(),
            Vec::new(),
        )
    }

    pub(crate) const PALETTE_GROUPS: [&'static str; 7] = [
        "tabs",
        "panes",
        "terminal",
        "appearance",
        "display",
        "connections",
        "tools",
    ];

    pub(crate) const PALETTE_COMMANDS: [PaletteCmd; 50] = [
        PaletteCmd {
            id: "new_tab",
            label: "New tab",
            group: "tabs",
        },
        PaletteCmd {
            id: "close_pane",
            label: "Close tab or pane",
            group: "tabs",
        },
        PaletteCmd {
            id: "new_tab_profile",
            label: "New tab with profile...",
            group: "tabs",
        },
        PaletteCmd {
            id: "switch_profile",
            label: "Switch profile...",
            group: "tabs",
        },
        PaletteCmd {
            id: "rename_tab",
            label: "Rename tab...",
            group: "tabs",
        },
        PaletteCmd {
            id: "set_tab_color",
            label: "Cycle tab color",
            group: "tabs",
        },
        PaletteCmd {
            id: "close_other_tabs",
            label: "Close other tabs",
            group: "tabs",
        },
        PaletteCmd {
            id: "split_right",
            label: "Split pane right",
            group: "panes",
        },
        PaletteCmd {
            id: "split_down",
            label: "Split pane down",
            group: "panes",
        },
        PaletteCmd {
            id: "focus_left",
            label: "Focus pane left",
            group: "panes",
        },
        PaletteCmd {
            id: "focus_right",
            label: "Focus pane right",
            group: "panes",
        },
        PaletteCmd {
            id: "focus_up",
            label: "Focus pane up",
            group: "panes",
        },
        PaletteCmd {
            id: "focus_down",
            label: "Focus pane down",
            group: "panes",
        },
        PaletteCmd {
            id: "detach_pane_to_tab",
            label: "Detach pane to new tab",
            group: "panes",
        },
        PaletteCmd {
            id: "toggle_broadcast",
            label: "Toggle broadcast input",
            group: "panes",
        },
        PaletteCmd {
            id: "toggle_pane_zoom",
            label: "Zoom pane",
            group: "panes",
        },
        PaletteCmd {
            id: "equalize_splits",
            label: "Equalize splits",
            group: "panes",
        },
        PaletteCmd {
            id: "rotate_split",
            label: "Rotate split axis",
            group: "panes",
        },
        PaletteCmd {
            id: "swap_pane_next",
            label: "Swap pane with next",
            group: "panes",
        },
        PaletteCmd {
            id: "search",
            label: "Search scrollback",
            group: "terminal",
        },
        PaletteCmd {
            id: "clear",
            label: "Clear scrollback",
            group: "terminal",
        },
        PaletteCmd {
            id: "paste",
            label: "Paste clipboard",
            group: "terminal",
        },
        PaletteCmd {
            id: "copy",
            label: "Copy selection",
            group: "terminal",
        },
        PaletteCmd {
            id: "select_all",
            label: "Select all",
            group: "terminal",
        },
        PaletteCmd {
            id: "prompt_prev",
            label: "Jump to previous prompt",
            group: "terminal",
        },
        PaletteCmd {
            id: "prompt_next",
            label: "Jump to next prompt",
            group: "terminal",
        },
        PaletteCmd {
            id: "copy_last_output",
            label: "Copy last command output",
            group: "terminal",
        },
        PaletteCmd {
            id: "jump_prev_error",
            label: "Jump to previous error",
            group: "terminal",
        },
        PaletteCmd {
            id: "jump_next_error",
            label: "Jump to next error",
            group: "terminal",
        },
        PaletteCmd {
            id: "open_last_output_pager",
            label: "Open last output in pager",
            group: "terminal",
        },
        PaletteCmd {
            id: "toggle_read_only",
            label: "Toggle read-only mode",
            group: "terminal",
        },
        PaletteCmd {
            id: "toggle_block_selection",
            label: "Block (rectangular) selection",
            group: "terminal",
        },
        PaletteCmd {
            id: "hints",
            label: "Show hints overlay",
            group: "terminal",
        },
        PaletteCmd {
            id: "export_txt",
            label: "Export scrollback as TXT",
            group: "terminal",
        },
        PaletteCmd {
            id: "export_html",
            label: "Export scrollback as HTML",
            group: "terminal",
        },
        PaletteCmd {
            id: "theme_next",
            label: "Next theme",
            group: "appearance",
        },
        PaletteCmd {
            id: "theme_prev",
            label: "Previous theme",
            group: "appearance",
        },
        PaletteCmd {
            id: "zoom_in",
            label: "Increase font size",
            group: "appearance",
        },
        PaletteCmd {
            id: "zoom_out",
            label: "Decrease font size",
            group: "appearance",
        },
        PaletteCmd {
            id: "zoom_reset",
            label: "Reset font size",
            group: "appearance",
        },
        PaletteCmd {
            id: "font_next",
            label: "Next font family",
            group: "appearance",
        },
        PaletteCmd {
            id: "new_display",
            label: "New local display",
            group: "display",
        },
        PaletteCmd {
            id: "ssh_manager",
            label: "SSH manager",
            group: "connections",
        },
        PaletteCmd {
            id: "rdp_manager",
            label: "RDP manager",
            group: "connections",
        },
        PaletteCmd {
            id: "settings",
            label: "Open settings",
            group: "tools",
        },
        PaletteCmd {
            id: "monitor_activity",
            label: "Toggle activity monitor",
            group: "tools",
        },
        PaletteCmd {
            id: "monitor_finish",
            label: "Toggle command-finish monitor",
            group: "tools",
        },
        PaletteCmd {
            id: "monitor_silence",
            label: "Cycle silence monitor (10/30/60s)",
            group: "tools",
        },
        PaletteCmd {
            id: "snippets",
            label: "Snippets (quick commands)",
            group: "tools",
        },
        PaletteCmd {
            id: "unicode_picker",
            label: "Unicode / emoji picker",
            group: "tools",
        },
    ];

}
