//! UI strings. English is the default; Persian is used only when the system
//! locale is Persian (fa / fa-IR / fa_IR...). Persian UI is right-to-left.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Fa,
}

pub fn lang_from_locale(locale: &str) -> Lang {
    let lower = locale.trim().to_ascii_lowercase();
    let is_fa = lower == "fa"
        || lower.starts_with("fa-")
        || lower.starts_with("fa_")
        || lower.starts_with("fa.");
    if is_fa {
        Lang::Fa
    } else {
        Lang::En
    }
}

pub fn detect_lang() -> Lang {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(value) = std::env::var(key) {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            return lang_from_locale(value);
        }
    }
    Lang::En
}

pub struct Msg {
    pub new_tab: &'static str,
    pub settings: &'static str,
    pub minimize: &'static str,
    pub maximize: &'static str,
    pub restore: &'static str,
    pub close: &'static str,
    pub close_settings: &'static str,
    pub close_tab: &'static str,
    pub tab_list_title: &'static str,
    pub settings_title: &'static str,
    pub tab_appearance: &'static str,
    pub tab_terminal: &'static str,
    pub appearance_mode: &'static str,
    pub mode_light: &'static str,
    pub mode_dark: &'static str,
    pub mode_system: &'static str,
    pub mode_hint: &'static str,
    pub color_theme: &'static str,
    pub terminal_section: &'static str,
    pub cursor_style: &'static str,
    pub cursor_block: &'static str,
    pub cursor_bar: &'static str,
    pub cursor_underline: &'static str,
    pub cursor_blink: &'static str,
    pub close_on_exit: &'static str,
    pub confirm_paste: &'static str,
    pub allow_osc52: &'static str,
    pub osc52_read_policy: &'static str,
    pub osc52_read_off: &'static str,
    pub osc52_read_ask: &'static str,
    pub osc52_read_on: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_section: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_guide_open: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_guide_hint: &'static str,
    pub android_guide_title: &'static str,
    pub android_guide_intro: &'static str,
    pub android_guide_battery: &'static str,
    pub android_guide_phantom: &'static str,
    pub android_guide_notifications: &'static str,
    pub android_guide_app_settings: &'static str,
    pub android_guide_dev_options: &'static str,
    pub android_guide_allow_notifications: &'static str,
    pub android_guide_close: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_grant_storage: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_reset_rootfs: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_reset_rootfs_confirm: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_reset_requested: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rootfs_usage: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rootfs_usage_unavailable: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_backup_rootfs: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_restore_rootfs: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_restore_rootfs_confirm: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_backup_running: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_backup_done: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_backup_failed: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_restore_missing: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_restore_requested: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_boot_enable: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_boot_disable: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_boot_enabled: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_boot_disabled: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_diagnostics: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_ignore_battery: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_shared_saved: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_setup_title: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_setup_progress: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_setup_hint: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_setup_failed: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_setup_retry: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_setup_cancel_restore: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_section: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_hint: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_token_hint: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_disabled: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_enable: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_copy: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_regenerate: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_disable: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_copied: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_enabled: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_failed: &'static str,
    pub typography: &'static str,
    pub font_size: &'static str,
    pub line_height: &'static str,
    pub padding: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub shell: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub shell_hint: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub shell_bash: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub shell_zsh: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub shell_fish: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub shell_set: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub shell_installing: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub shell_install_failed: &'static str,
    pub starship: &'static str,
    pub starship_hint: &'static str,
    pub starship_saved: &'static str,
    pub starship_failed: &'static str,
    pub starship_init_failed: &'static str,
    pub starship_installing: &'static str,
    pub starship_installed: &'static str,
    pub starship_install_failed: &'static str,
    pub restore_session: &'static str,
    pub restore_session_hint: &'static str,
    pub reset_defaults: &'static str,
    pub theme_dark: &'static str,
    pub theme_light: &'static str,
    pub default_tab: &'static str,
    pub could_not_start_shell: &'static str,
    pub process_exited: &'static str,
    pub search_placeholder: &'static str,
    pub palette_placeholder: &'static str,
    pub palette_empty: &'static str,
    pub palette_hint: &'static str,
    pub paste_title: &'static str,
    pub paste_line1: &'static str,
    pub paste_line2: &'static str,
    pub paste_confirm: &'static str,
    pub paste_cancel: &'static str,
    pub copy_action: &'static str,
    pub paste_action: &'static str,
    pub select_all: &'static str,
    pub copied: &'static str,
    pub nothing_to_copy: &'static str,
    pub copy_failed: &'static str,
    pub last_output_copied: &'static str,
    pub no_last_output: &'static str,
    pub no_error_mark: &'static str,
    pub pager_failed: &'static str,
    pub clipboard_empty: &'static str,
    pub clipboard_read_title: &'static str,
    pub clipboard_read_line1: &'static str,
    pub clipboard_read_line2: &'static str,
    pub clipboard_read_confirm: &'static str,
    pub clipboard_read_cancel: &'static str,
    pub zmodem_confirm_title: &'static str,
    pub zmodem_confirm_download: &'static str,
    pub zmodem_confirm_upload: &'static str,
    pub zmodem_confirm_destination_download: &'static str,
    pub zmodem_confirm_destination_upload: &'static str,
    pub zmodem_confirm_allow: &'static str,
    pub zmodem_confirm_cancel: &'static str,
    pub read_only_toast: &'static str,
    pub rename_tab_placeholder: &'static str,
    pub flow_paused_banner: &'static str,
    pub broadcast_label: &'static str,
    #[allow(dead_code)]
    pub profiles: &'static str,
    pub selection_block: &'static str,
    pub hint_open: &'static str,
    pub zoom_label: &'static str,
    pub list_snippets_title: &'static str,
    pub list_snippets_placeholder: &'static str,
    pub list_ssh_title: &'static str,
    pub list_ssh_placeholder: &'static str,
    pub list_unicode_title: &'static str,
    pub list_unicode_placeholder: &'static str,
    pub no_hints: &'static str,
    pub export_failed: &'static str,
    pub exported_to: &'static str,
    pub open_url: &'static str,
    pub select_output: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub share: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub shared_selection: &'static str,
    pub no_profiles: &'static str,
    pub profile_switched: &'static str,
    pub silence_monitor_on: &'static str,
    pub silence_monitor_off: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub settings_reloaded: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub settings_not_found: &'static str,
    pub finish_notice_title: &'static str,
    pub finish_notice_exit: &'static str,
    pub finish_notice_done: &'static str,
    pub bell_notice_title: &'static str,
    pub bell_notice_body: &'static str,
    pub activity_notice_title: &'static str,
    pub activity_notice_body: &'static str,
    pub silence_notice_title: &'static str,
    pub silence_notice_body: &'static str,
    pub key_hints: &'static str,
    pub key_zoom: &'static str,
    pub key_broadcast: &'static str,
    pub key_read_only: &'static str,
    pub zmodem_download: &'static str,
    pub zmodem_upload: &'static str,
    pub zmodem_failed: &'static str,
    pub zmodem_finished: &'static str,
    pub zmodem_exit_code: &'static str,
    pub zmodem_terminated: &'static str,
    pub zmodem_picker_failed: &'static str,
    pub zmodem_no_file: &'static str,
    pub zmodem_upload_started: &'static str,
    pub zmodem_upload_start_failed: &'static str,
    pub zmodem_error: &'static str,
    pub zmodem_download_started: &'static str,
    pub zmodem_download_start_failed: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub zmodem_choose_file: &'static str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub zmodem_picker_open_failed: &'static str,
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub zmodem_upload_needs_file: &'static str,
}

static EN: Msg = Msg {
    new_tab: "New tab (Ctrl+Shift+T)",
    settings: "Settings (Ctrl+,)",
    minimize: "Minimize",
    maximize: "Maximize",
    restore: "Restore",
    close: "Close",
    close_settings: "Close settings",
    close_tab: "Close tab",
    tab_list_title: "All tabs",
    settings_title: "Settings",
    tab_appearance: "Appearance",
    tab_terminal: "Terminal",
    appearance_mode: "Appearance mode",
    mode_light: "Light",
    mode_dark: "Dark",
    mode_system: "Follow system",
    mode_hint: "Follow system matches the device's light or dark mode",
    color_theme: "Color theme",
    terminal_section: "Terminal behavior",
    cursor_style: "Cursor style",
    cursor_block: "Block",
    cursor_bar: "Bar",
    cursor_underline: "Underline",
    cursor_blink: "Blink cursor",
    close_on_exit: "Close tab when the shell exits",
    confirm_paste: "Confirm unsafe paste",
    allow_osc52: "Allow clipboard writes from apps (OSC 52)",
    osc52_read_policy: "Clipboard reads from apps (OSC 52)",
    osc52_read_off: "Off",
    osc52_read_ask: "Ask",
    osc52_read_on: "On",
    android_section: "Rootfs & storage",
    android_guide_open: "Background survival guide",
    android_guide_hint: "Keep the Linux session alive when Darky is in the background",
    android_guide_title: "Keep Darky alive in the background",
    android_guide_intro: "Darky runs a foreground service with wake-lock controls in its notification. For long background builds or downloads:",
    android_guide_battery: "Set Battery usage for Darky to Unrestricted and allow background activity.",
    android_guide_phantom: "Android 12+: enable “Disable child process restrictions” in Developer options to stop the Phantom Process Killer.",
    android_guide_notifications: "Allow notifications so the session controls stay visible.",
    android_guide_app_settings: "Open app settings",
    android_guide_dev_options: "Open developer options",
    android_guide_allow_notifications: "Allow notifications",
    android_guide_close: "Close",
    android_grant_storage: "Grant storage access",
    android_reset_rootfs: "Reset Linux rootfs",
    android_reset_rootfs_confirm: "Tap again to erase Linux rootfs",
    android_reset_requested: "Linux rootfs will be reinstalled on next launch",
    android_rootfs_usage: "Rootfs disk usage",
    android_rootfs_usage_unavailable: "Rootfs disk usage is not available yet",
    android_backup_rootfs: "Back up Linux rootfs",
    android_restore_rootfs: "Restore rootfs backup",
    android_restore_rootfs_confirm: "Tap again to restore rootfs backup",
    android_backup_running: "Backing up Linux rootfs…",
    android_backup_done: "Linux rootfs backup saved",
    android_backup_failed: "Could not back up Linux rootfs",
    android_restore_missing: "No rootfs backup found",
    android_restore_requested: "Rootfs backup will be restored on next launch",
    android_boot_enable: "Enable start on boot",
    android_boot_disable: "Disable start on boot",
    android_boot_enabled: "Darky will start on boot",
    android_boot_disabled: "Start on boot disabled",
    android_diagnostics: "Run background diagnostics",
    android_ignore_battery: "Allow unrestricted battery",
    android_shared_saved: "Received file saved to {}",
    android_setup_title: "Setting up Linux",
    android_setup_progress: "Extracting the Debian root filesystem…",
    android_setup_hint: "This runs only once. Darky opens your terminal as soon as setup finishes.",
    android_setup_failed: "Linux setup failed",
    android_setup_retry: "Retry",
    android_setup_cancel_restore: "Cancel restore",
    android_rc_section: "Remote control",
    android_rc_hint: "Allow ADB and automation apps to run commands in Darky with a secret token.",
    android_rc_token_hint: "Send RUN_COMMAND intents with this token; regenerate it if it leaks.",
    android_rc_disabled: "Remote control is off",
    android_rc_enable: "Enable remote control",
    android_rc_copy: "Copy token",
    android_rc_regenerate: "Regenerate token",
    android_rc_disable: "Disable",
    android_rc_copied: "Token copied to clipboard",
    android_rc_enabled: "Remote control enabled. Copy the token below.",
    android_rc_failed: "Could not update remote control",
    typography: "Typography",
    font_size: "Font size",
    line_height: "Line height",
    padding: "Padding",
    shell: "Shell",
    shell_hint: "New tabs use the selected shell; Zsh/Fish install on demand inside Linux",
    shell_bash: "Bash",
    shell_zsh: "Zsh",
    shell_fish: "Fish",
    shell_set: "Shell set to {}. Open a new tab to use it.",
    shell_installing: "Installing shell inside Linux…",
    shell_install_failed: "Could not install shell: ",
    starship: "Starship theme",
    starship_hint: "Applies the palette and enables Starship in your shell",
    starship_saved: "Starship theme set to {}. Open a new tab to see it.",
    starship_failed: "Could not update Starship config: ",
    starship_init_failed: "Could not enable Starship in shell rc: ",
    starship_installing: "Installing Starship prompt…",
    starship_installed: "Starship installed and enabled. Open a new tab to see it.",
    starship_install_failed: "Could not install Starship: ",
    restore_session: "Restore previous session",
    restore_session_hint: "Reopen the tabs and panes from the last window",
    reset_defaults: "Reset to defaults",
    theme_dark: "Dark",
    theme_light: "Light",
    default_tab: "Terminal",
    could_not_start_shell: "Could not start shell: ",
    process_exited: "process exited",
    search_placeholder: "Search scrollback...",
    palette_placeholder: "Type a command...",
    palette_empty: "No matching commands",
    palette_hint: "Enter run   Esc close",
    paste_title: "Paste unsafe text?",
    paste_line1: "The clipboard has multiple lines or sensitive commands",
    paste_line2: "while bracketed paste is off. Paste anyway?",
    paste_confirm: "Paste anyway (Enter)",
    paste_cancel: "Cancel (Esc)",
    copy_action: "Copy",
    paste_action: "Paste",
    select_all: "Select all",
    copied: "Copied to clipboard",
    nothing_to_copy: "Nothing selected to copy",
    copy_failed: "Could not copy to clipboard",
    last_output_copied: "Copied last command output",
    no_last_output: "No finished command output",
    no_error_mark: "No failed command found",
    pager_failed: "Could not open output pager",
    clipboard_empty: "Clipboard is empty",
    clipboard_read_title: "Program wants to read the clipboard?",
    clipboard_read_line1: "A program in the terminal requested clipboard contents.",
    clipboard_read_line2: "Share the current clipboard with it?",
    clipboard_read_confirm: "Allow read (Enter)",
    clipboard_read_cancel: "Deny (Esc)",
    zmodem_confirm_title: "Allow ZModem transfer?",
    zmodem_confirm_download: "A program in the terminal wants to save files from this session.",
    zmodem_confirm_upload: "A program in the terminal wants to send a file from this device.",
    zmodem_confirm_destination_download: "Destination: {}",
    zmodem_confirm_destination_upload: "Choose a file to send to: {}",
    zmodem_confirm_allow: "Allow (Enter)",
    zmodem_confirm_cancel: "Cancel (Esc)",
    read_only_toast: "Tab is Read-Only",
    rename_tab_placeholder: "Type a new tab name...",
    flow_paused_banner: "Output paused by Ctrl+S — Tap to resume (Ctrl+Q)",
    broadcast_label: "BROADCAST",
    profiles: "Profiles",
    selection_block: "Block",
    hint_open: "Open",
    zoom_label: "ZOOM",
    list_snippets_title: "Snippets",
    list_snippets_placeholder: "Search snippets...",
    list_ssh_title: "SSH manager",
    list_ssh_placeholder: "Search SSH hosts...",
    list_unicode_title: "Unicode / Emoji",
    list_unicode_placeholder: "Search name or U+2713...",
    no_hints: "No hints on screen",
    export_failed: "Export failed: {}",
    exported_to: "Exported to {}",
    open_url: "Open URL",
    select_output: "Select Output",
    share: "Share",
    shared_selection: "Shared selection",
    no_profiles: "No profiles configured",
    profile_switched: "Profile: {}",
    silence_monitor_on: "Silence monitor: {}s",
    silence_monitor_off: "Silence monitor off",
    settings_reloaded: "Settings reloaded",
    settings_not_found: "Settings file not found",
    finish_notice_title: "Command finished in {}",
    finish_notice_exit: "Exit code {}",
    finish_notice_done: "Command finished",
    bell_notice_title: "Bell in {}",
    bell_notice_body: "The terminal rang the bell",
    activity_notice_title: "Activity in {}",
    activity_notice_body: "New output arrived in a monitored tab",
    silence_notice_title: "Tab '{}' has been silent for {}s",
    silence_notice_body: "Monitored tab produced no output",
    key_hints: "Hints",
    key_zoom: "Zoom",
    key_broadcast: "Bcast",
    key_read_only: "RO",
    zmodem_download: "download",
    zmodem_upload: "upload",
    zmodem_failed: "ZModem {} failed ({}): {}",
    zmodem_finished: "ZModem {} finished: {}",
    zmodem_exit_code: "exit code {}",
    zmodem_terminated: "terminated by signal",
    zmodem_picker_failed: "ZModem: file picker failed",
    zmodem_no_file: "ZModem: no file picked",
    zmodem_upload_started: "ZModem upload started",
    zmodem_upload_start_failed: "ZModem upload failed to start",
    zmodem_error: "ZModem: {}",
    zmodem_download_started: "ZModem download started: {}",
    zmodem_download_start_failed: "ZModem download failed to start",
    zmodem_choose_file: "ZModem: choose a file to send",
    zmodem_picker_open_failed: "ZModem: could not open file picker",
    zmodem_upload_needs_file: "ZModem upload needs a selected file",
};

static FA: Msg = Msg {
    new_tab: "تب جدید (Ctrl+Shift+T)",
    settings: "تنظیمات (Ctrl+,)",
    minimize: "کوچک کردن",
    maximize: "بزرگ کردن",
    restore: "بازگردانی",
    close: "بستن",
    close_settings: "بستن تنظیمات",
    close_tab: "بستن تب",
    tab_list_title: "همهٔ تب‌ها",
    settings_title: "تنظیمات",
    tab_appearance: "ظاهر",
    tab_terminal: "ترمینال",
    appearance_mode: "حالت ظاهر",
    mode_light: "روشن",
    mode_dark: "تیره",
    mode_system: "همگام با سیستم",
    mode_hint: "همگام با سیستم از حالت روشن یا تیره دستگاه پیروی می‌کند",
    color_theme: "تم رنگی",
    terminal_section: "رفتار ترمینال",
    cursor_style: "شکل نشانگر",
    cursor_block: "بلوک",
    cursor_bar: "خط عمودی",
    cursor_underline: "زیرخط",
    cursor_blink: "چشمک‌زدن نشانگر",
    close_on_exit: "بستن تب هنگام خروج شل",
    confirm_paste: "تأیید چسباندن ناامن",
    allow_osc52: "اجازهٔ نوشتن در کلیپ‌بورد به برنامه‌ها (OSC 52)",
    osc52_read_policy: "خواندن کلیپ‌بورد توسط برنامه‌ها (OSC 52)",
    osc52_read_off: "خاموش",
    osc52_read_ask: "پرسیدن",
    osc52_read_on: "روشن",
    android_section: "روت‌اف‌اس و حافظه",
    android_guide_open: "راهنمای بقا در پس‌زمینه",
    android_guide_hint: "زنده نگه داشتن نشست لینوکس وقتی Darky در پس‌زمینه است",
    android_guide_title: "Darky را در پس‌زمینه زنده نگه دارید",
    android_guide_intro: "Darky یک سرویس پیش‌زمینه با کنترل‌های WakeLock در اعلان اجرا می‌کند. برای ساخت‌ها یا دانلودهای طولانی در پس‌زمینه:",
    android_guide_battery: "مصرف باتری Darky را روی «نامحدود» بگذارید و فعالیت پس‌زمینه را مجاز کنید.",
    android_guide_phantom: "اندروید ۱۲+: در گزینه‌های توسعه‌دهنده «Disable child process restrictions» را فعال کنید تا Phantom Process Killer متوقف شود.",
    android_guide_notifications: "اعلان‌ها را مجاز کنید تا کنترل‌های نشست نمایان بمانند.",
    android_guide_app_settings: "باز کردن تنظیمات برنامه",
    android_guide_dev_options: "باز کردن گزینه‌های توسعه‌دهنده",
    android_guide_allow_notifications: "مجاز کردن اعلان‌ها",
    android_guide_close: "بستن",
    android_grant_storage: "اعطای دسترسی حافظه",
    android_reset_rootfs: "بازنشانی روت‌اف‌اس لینوکس",
    android_reset_rootfs_confirm: "دوباره بزنید تا روت‌اف‌اس لینوکس پاک شود",
    android_reset_requested: "روت‌اف‌اس لینوکس در اجرای بعدی دوباره نصب می‌شود",
    android_rootfs_usage: "حجم مصرفی روت‌اف‌اس",
    android_rootfs_usage_unavailable: "حجم مصرفی روت‌اف‌اس هنوز در دسترس نیست",
    android_backup_rootfs: "پشتیبان‌گیری از روت‌اف‌اس لینوکس",
    android_restore_rootfs: "بازیابی پشتیبان روت‌اف‌اس",
    android_restore_rootfs_confirm: "دوباره بزنید تا پشتیبان روت‌اف‌اس بازیابی شود",
    android_backup_running: "در حال پشتیبان‌گیری از روت‌اف‌اس لینوکس…",
    android_backup_done: "پشتیبان روت‌اف‌اس لینوکس ذخیره شد",
    android_backup_failed: "پشتیبان‌گیری از روت‌اف‌اس لینوکس ممکن نشد",
    android_restore_missing: "پشتیبان روت‌اف‌اس پیدا نشد",
    android_restore_requested: "پشتیبان روت‌اف‌اس در اجرای بعدی بازیابی می‌شود",
    android_boot_enable: "فعال‌سازی اجرا هنگام بوت",
    android_boot_disable: "غیرفعال‌سازی اجرا هنگام بوت",
    android_boot_enabled: "Darky هنگام بوت اجرا می‌شود",
    android_boot_disabled: "اجرای هنگام بوت غیرفعال شد",
    android_diagnostics: "تشخیص پس‌زمینه",
    android_ignore_battery: "اجازهٔ مصرف نامحدود باتری",
    android_shared_saved: "فایل دریافتی در {} ذخیره شد",
    android_setup_title: "راه‌اندازی لینوکس",
    android_setup_progress: "در حال استخراج فایل‌سیستم پایهٔ دبیان…",
    android_setup_hint: "این کار فقط یک‌بار انجام می‌شود. ترمینال پس از پایان راه‌اندازی باز می‌شود.",
    android_setup_failed: "راه‌اندازی لینوکس ناموفق بود",
    android_setup_retry: "تلاش دوباره",
    android_setup_cancel_restore: "لغو بازیابی",
    android_rc_section: "کنترل از راه دور",
    android_rc_hint: "اجازه دادن به ADB و برنامه‌های خودکار برای اجرای دستور در Darky با یک توکن مخفی.",
    android_rc_token_hint: "Intentهای RUN_COMMAND را با این توکن بفرستید؛ اگر لو رفت دوباره تولید کنید.",
    android_rc_disabled: "کنترل از راه دور خاموش است",
    android_rc_enable: "فعال‌سازی کنترل از راه دور",
    android_rc_copy: "کپی توکن",
    android_rc_regenerate: "تولید دوبارهٔ توکن",
    android_rc_disable: "غیرفعال‌سازی",
    android_rc_copied: "توکن در کلیپ‌بورد کپی شد",
    android_rc_enabled: "کنترل از راه دور فعال شد. توکن زیر را کپی کنید.",
    android_rc_failed: "به‌روزرسانی کنترل از راه دور ممکن نشد",
    typography: "فونت",
    font_size: "اندازهٔ فونت",
    line_height: "ارتفاع خط",
    padding: "حاشیهٔ داخلی",
    shell: "شل",
    shell_hint: "تب‌های جدید با شل انتخاب‌شده باز می‌شوند؛ Zsh/Fish هنگام انتخاب داخل لینوکس نصب می‌شوند",
    shell_bash: "Bash",
    shell_zsh: "Zsh",
    shell_fish: "Fish",
    shell_set: "شل روی {} تنظیم شد. برای استفاده، تب جدید باز کنید.",
    shell_installing: "در حال نصب شل داخل لینوکس…",
    shell_install_failed: "نصب شل ممکن نشد: ",
    starship: "تم Starship",
    starship_hint: "پالت اعمال و Starship در شل فعال می‌شود",
    starship_saved: "تم Starship روی {} تنظیم شد. برای دیدن آن تب جدید باز کنید.",
    starship_failed: "به‌روزرسانی کانفیگ Starship ممکن نشد: ",
    starship_init_failed: "فعال‌سازی Starship در فایل راه‌انداز شل ممکن نشد: ",
    starship_installing: "در حال نصب پرامپت Starship…",
    starship_installed: "Starship نصب و فعال شد. برای دیدن آن تب جدید باز کنید.",
    starship_install_failed: "نصب Starship ممکن نشد: ",
    restore_session: "بازگردانی سشن قبلی",
    restore_session_hint: "تب‌ها و پنل‌های پنجرهٔ قبل دوباره باز شوند",
    reset_defaults: "بازگشت به پیش‌فرض‌ها",
    theme_dark: "تیره",
    theme_light: "روشن",
    default_tab: "ترمینال",
    could_not_start_shell: "اجرای شل ممکن نشد: ",
    process_exited: "فرایند خارج شد",
    search_placeholder: "جستجو در خروجی...",
    palette_placeholder: "یک دستور را تایپ کنید...",
    palette_empty: "دستوری پیدا نشد",
    palette_hint: "Enter اجرا   Esc بستن",
    paste_title: "چسباندن متن ناامن؟",
    paste_line1: "متن کلیپ‌بورد چندخطی است یا دستور حساسی دارد",
    paste_line2: "و حالت چسباندن براکتی خاموش است. باز هم بچسبانم؟",
    paste_confirm: "بچسبان (Enter)",
    paste_cancel: "لغو (Esc)",
    copy_action: "کپی",
    paste_action: "بچسبان",
    select_all: "انتخاب همه",
    copied: "در کلیپ‌بورد کپی شد",
    nothing_to_copy: "متنی برای کپی انتخاب نشده",
    copy_failed: "کپی در کلیپ‌بورد ممکن نشد",
    last_output_copied: "خروجی آخرین دستور کپی شد",
    no_last_output: "خروجی دستور تمام‌شده‌ای وجود ندارد",
    no_error_mark: "دستور ناموفقی پیدا نشد",
    pager_failed: "باز کردن نمایشگر خروجی ممکن نشد",
    clipboard_empty: "کلیپ‌بورد خالی است",
    clipboard_read_title: "برنامه می‌خواهد کلیپ‌بورد را بخواند؟",
    clipboard_read_line1: "برنامه‌ای در ترمینال محتوای کلیپ‌بورد را درخواست کرد.",
    clipboard_read_line2: "کلیپ‌بورد فعلی با آن به اشتراک گذاشته شود؟",
    clipboard_read_confirm: "اجازهٔ خواندن (Enter)",
    clipboard_read_cancel: "رد (Esc)",
    zmodem_confirm_title: "اجازهٔ انتقال ZModem؟",
    zmodem_confirm_download: "برنامه‌ای در ترمینال می‌خواهد فایل‌هایی را از این نشست ذخیره کند.",
    zmodem_confirm_upload: "برنامه‌ای در ترمینال می‌خواهد فایلی را از این دستگاه بفرستد.",
    zmodem_confirm_destination_download: "مقصد: {}",
    zmodem_confirm_destination_upload: "فایلی برای ارسال به این مقصد انتخاب کنید: {}",
    zmodem_confirm_allow: "اجازه (Enter)",
    zmodem_confirm_cancel: "لغو (Esc)",
    read_only_toast: "این تب فقط‌خواندنی است",
    rename_tab_placeholder: "نام جدید تب را بنویسید...",
    flow_paused_banner: "خروجی با Ctrl+S متوقف شد — برای ادامه ضربه بزنید (Ctrl+Q)",
    broadcast_label: "پخش همگانی",
    profiles: "پروفایل‌ها",
    selection_block: "بلوک",
    hint_open: "باز کردن",
    zoom_label: "بزرگ‌نمایی",
    list_snippets_title: "قطعه‌کدها",
    list_snippets_placeholder: "جستجو در قطعه‌کدها...",
    list_ssh_title: "مدیریت SSH",
    list_ssh_placeholder: "جستجو در میزبان‌های SSH...",
    list_unicode_title: "یونیکد / ایموجی",
    list_unicode_placeholder: "جستجوی نام یا U+2713...",
    no_hints: "هیچ راهنمایی روی صفحه نیست",
    export_failed: "خروجی گرفتن ناموفق بود: {}",
    exported_to: "در {} ذخیره شد",
    open_url: "باز کردن نشانی",
    select_output: "انتخاب خروجی",
    share: "اشتراک‌گذاری",
    shared_selection: "انتخاب به اشتراک گذاشته شد",
    no_profiles: "هیچ پروفایلی پیکربندی نشده",
    profile_switched: "پروفایل: {}",
    silence_monitor_on: "پایش سکوت: {} ثانیه",
    silence_monitor_off: "پایش سکوت خاموش است",
    settings_reloaded: "تنظیمات دوباره بارگذاری شد",
    settings_not_found: "فایل تنظیمات پیدا نشد",
    finish_notice_title: "دستور در {} تمام شد",
    finish_notice_exit: "کد خروج {}",
    finish_notice_done: "دستور تمام شد",
    bell_notice_title: "زنگ در {}",
    bell_notice_body: "ترمینال زنگ زد",
    activity_notice_title: "فعالیت در {}",
    activity_notice_body: "خروجی تازه در یک تب پایش‌شده رسید",
    silence_notice_title: "تب «{}» برای {} ثانیه ساکت بوده",
    silence_notice_body: "تب پایش‌شده خروجی تولید نکرد",
    key_hints: "راهنما",
    key_zoom: "بزرگ‌نمایی",
    key_broadcast: "همگانی",
    key_read_only: "فقط‌خواندنی",
    zmodem_download: "دانلود",
    zmodem_upload: "بارگذاری",
    zmodem_failed: "ZModem {} ناموفق بود ({}): {}",
    zmodem_finished: "ZModem {} پایان یافت: {}",
    zmodem_exit_code: "کد خروج {}",
    zmodem_terminated: "با سیگنال خاتمه یافت",
    zmodem_picker_failed: "ZModem: انتخابگر فایل ناموفق بود",
    zmodem_no_file: "ZModem: فایلی انتخاب نشد",
    zmodem_upload_started: "بارگذاری ZModem آغاز شد",
    zmodem_upload_start_failed: "آغاز بارگذاری ZModem ناموفق بود",
    zmodem_error: "ZModem: {}",
    zmodem_download_started: "دانلود ZModem آغاز شد: {}",
    zmodem_download_start_failed: "آغاز دانلود ZModem ناموفق بود",
    zmodem_choose_file: "ZModem: فایلی برای ارسال انتخاب کنید",
    zmodem_picker_open_failed: "ZModem: باز کردن انتخابگر فایل ممکن نشد",
    zmodem_upload_needs_file: "بارگذاری ZModem به فایل انتخاب‌شده نیاز دارد",
};

/// Replace the single `{}` placeholder in a localized template.
pub fn fmt_arg(template: &str, arg: &str) -> String {
    template.replacen("{}", arg, 1)
}

/// Replace each `{}` placeholder in a localized template in order.
pub fn fmt_args(template: &str, args: &[&str]) -> String {
    let mut out = template.to_string();
    for arg in args {
        if let Some(index) = out.find("{}") {
            out.replace_range(index..index + 2, arg);
        } else {
            break;
        }
    }
    out
}

/// Localized command palette labels keyed by action id.
pub fn palette_label(lang: Lang, id: &str) -> Option<&'static str> {
    let label = match (lang, id) {
        (Lang::En, "new_tab") => "New tab",
        (Lang::En, "close_pane") => "Close tab or pane",
        (Lang::En, "split_right") => "Split pane right",
        (Lang::En, "split_down") => "Split pane down",
        (Lang::En, "search") => "Search scrollback",
        (Lang::En, "palette") => "Open command palette",
        (Lang::En, "settings") => "Open settings",
        (Lang::En, "clear") => "Clear scrollback",
        (Lang::En, "theme_next") => "Next theme",
        (Lang::En, "theme_prev") => "Previous theme",
        (Lang::En, "zoom_in") => "Increase font size",
        (Lang::En, "zoom_out") => "Decrease font size",
        (Lang::En, "zoom_reset") => "Reset font size",
        (Lang::En, "font_next") => "Next font family",
        (Lang::En, "paste") => "Paste clipboard",
        (Lang::En, "copy") => "Copy selection",
        (Lang::En, "select_all") => "Select all",
        (Lang::En, "focus_left") => "Focus pane left",
        (Lang::En, "focus_right") => "Focus pane right",
        (Lang::En, "focus_up") => "Focus pane up",
        (Lang::En, "focus_down") => "Focus pane down",
        (Lang::En, "prompt_prev") => "Jump to previous prompt",
        (Lang::En, "prompt_next") => "Jump to next prompt",
        (Lang::En, "copy_last_output") => "Copy last command output",
        (Lang::En, "jump_prev_error") => "Jump to previous error",
        (Lang::En, "jump_next_error") => "Jump to next error",
        (Lang::En, "open_last_output_pager") => "Open last output in pager",
        (Lang::Fa, "new_tab") => "تب جدید",
        (Lang::Fa, "close_pane") => "بستن تب یا پنل",
        (Lang::Fa, "split_right") => "تقسیم پنل به راست",
        (Lang::Fa, "split_down") => "تقسیم پنل به پایین",
        (Lang::Fa, "search") => "جستجو در خروجی",
        (Lang::Fa, "palette") => "باز کردن پالت دستورات",
        (Lang::Fa, "settings") => "باز کردن تنظیمات",
        (Lang::Fa, "clear") => "پاک کردن حافظهٔ خروجی",
        (Lang::Fa, "theme_next") => "تم بعدی",
        (Lang::Fa, "theme_prev") => "تم قبلی",
        (Lang::Fa, "zoom_in") => "افزایش اندازهٔ فونت",
        (Lang::Fa, "zoom_out") => "کاهش اندازهٔ فونت",
        (Lang::Fa, "zoom_reset") => "بازنشانی اندازهٔ فونت",
        (Lang::Fa, "font_next") => "فونت بعدی",
        (Lang::Fa, "paste") => "چسباندن از کلیپ‌بورد",
        (Lang::Fa, "copy") => "کپی انتخاب",
        (Lang::Fa, "select_all") => "انتخاب همه",
        (Lang::Fa, "focus_left") => "تمرکز روی پنل چپ",
        (Lang::Fa, "focus_right") => "تمرکز روی پنل راست",
        (Lang::Fa, "focus_up") => "تمرکز روی پنل بالا",
        (Lang::Fa, "focus_down") => "تمرکز روی پنل پایین",
        (Lang::Fa, "prompt_prev") => "پرش به پرامپت قبلی",
        (Lang::Fa, "prompt_next") => "پرش به پرامپت بعدی",
        (Lang::Fa, "copy_last_output") => "کپی خروجی آخرین دستور",
        (Lang::Fa, "jump_prev_error") => "پرش به خطای قبلی",
        (Lang::Fa, "jump_next_error") => "پرش به خطای بعدی",
        (Lang::Fa, "open_last_output_pager") => "نمایش خروجی آخر در نمایشگر",
        (Lang::En, "new_tab_profile") => "New tab with profile...",
        (Lang::En, "switch_profile") => "Switch profile...",
        (Lang::En, "toggle_read_only") => "Toggle read-only mode",
        (Lang::En, "rename_tab") => "Rename tab...",
        (Lang::En, "set_tab_color") => "Cycle tab color",
        (Lang::En, "close_other_tabs") => "Close other tabs",
        (Lang::En, "detach_pane_to_tab") => "Detach pane to new tab",
        (Lang::En, "toggle_pane_zoom") => "Zoom pane",
        (Lang::En, "equalize_splits") => "Equalize splits",
        (Lang::En, "rotate_split") => "Rotate split axis",
        (Lang::En, "swap_pane_next") => "Swap pane with next",
        (Lang::En, "toggle_block_selection") => "Block (rectangular) selection",
        (Lang::En, "hints") => "Show hints overlay",
        (Lang::En, "export_txt") => "Export scrollback as TXT",
        (Lang::En, "export_html") => "Export scrollback as HTML",
        (Lang::En, "snippets") => "Snippets (quick commands)",
        (Lang::En, "ssh_manager") => "SSH manager",
        (Lang::En, "unicode_picker") => "Unicode / emoji picker",
        (Lang::En, "monitor_activity") => "Toggle activity monitor",
        (Lang::En, "monitor_finish") => "Toggle command-finish monitor",
        (Lang::En, "monitor_silence") => "Cycle silence monitor (10/30/60s)",
        (Lang::En, "toggle_broadcast") => "Toggle broadcast input",
        (Lang::Fa, "new_tab_profile") => "تب جدید با پروفایل...",
        (Lang::Fa, "switch_profile") => "تغییر پروفایل...",
        (Lang::Fa, "toggle_read_only") => "فعال/غیرفعال کردن حالت فقط‌خواندنی",
        (Lang::Fa, "rename_tab") => "تغییر نام تب...",
        (Lang::Fa, "set_tab_color") => "چرخش رنگ تب",
        (Lang::Fa, "close_other_tabs") => "بستن سایر تب‌ها",
        (Lang::Fa, "detach_pane_to_tab") => "جدا کردن پنل به تب جدید",
        (Lang::Fa, "toggle_pane_zoom") => "بزرگ‌نمایی پنل",
        (Lang::Fa, "equalize_splits") => "یکسان‌سازی اندازهٔ پنل‌ها",
        (Lang::Fa, "rotate_split") => "چرخش محور تقسیم",
        (Lang::Fa, "swap_pane_next") => "جابه‌جایی پنل با پنل بعدی",
        (Lang::Fa, "toggle_block_selection") => "انتخاب بلوکی (مستطیلی)",
        (Lang::Fa, "hints") => "نمایش راهنمای پیوندها",
        (Lang::Fa, "export_txt") => "خروجی حافظه به TXT",
        (Lang::Fa, "export_html") => "خروجی حافظه به HTML",
        (Lang::Fa, "snippets") => "قطعه‌کدها (دستورهای سریع)",
        (Lang::Fa, "ssh_manager") => "مدیریت SSH",
        (Lang::Fa, "unicode_picker") => "انتخاب یونیکد / ایموجی",
        (Lang::Fa, "monitor_activity") => "فعال/غیرفعال کردن پایش فعالیت",
        (Lang::Fa, "monitor_finish") => "فعال/غیرفعال کردن پایش پایان دستور",
        (Lang::Fa, "monitor_silence") => "چرخهٔ پایش سکوت (10/30/60 ثانیه)",
        (Lang::Fa, "toggle_broadcast") => "فعال/غیرفعال کردن پخش ورودی",
        _ => return None,
    };
    Some(label)
}

pub fn messages(lang: Lang) -> &'static Msg {
    match lang {
        Lang::En => &EN,
        Lang::Fa => &FA,
    }
}

pub fn is_rtl(lang: Lang) -> bool {
    lang == Lang::Fa
}

pub fn theme_label(lang: Lang, id: &str, fallback: &str) -> String {
    let label = match (lang, id) {
        (Lang::Fa, "blue") => "آبی",
        (Lang::Fa, "orange") => "نارنجی",
        (Lang::Fa, "purple") => "بنفش",
        (Lang::Fa, "green") => "سبز",
        (Lang::Fa, "teal") => "فیروزه‌ای",
        (Lang::Fa, "rose") => "رز",
        (Lang::Fa, "blue-light") => "آبی روشن",
        (Lang::Fa, "orange-light") => "نارنجی روشن",
        (Lang::Fa, "purple-light") => "بنفش روشن",
        (Lang::Fa, "green-light") => "سبز روشن",
        (Lang::Fa, "teal-light") => "فیروزه‌ای روشن",
        (Lang::Fa, "rose-light") => "رز روشن",
        _ => return fallback.to_string(),
    };
    label.to_string()
}

const PERSIAN_DIGITS: [char; 10] = ['۰', '۱', '۲', '۳', '۴', '۵', '۶', '۷', '۸', '۹'];

pub fn fmt_num(lang: Lang, value: &str) -> String {
    if lang != Lang::Fa {
        return value.to_string();
    }
    value
        .chars()
        .map(|c| {
            if c.is_ascii_digit() {
                PERSIAN_DIGITS[(c as u8 - b'0') as usize]
            } else {
                c
            }
        })
        .collect()
}

pub fn fmt_px(lang: Lang, value: f32) -> String {
    format!("{}px", fmt_num(lang, &format!("{}", value.round() as i32)))
}

pub fn fmt_ratio(lang: Lang, value: f32) -> String {
    fmt_num(lang, &format!("{:.2}", value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_and_format_helpers_handle_persian_and_multiple_args() {
        assert_eq!(lang_from_locale("fa"), Lang::Fa);
        assert_eq!(lang_from_locale("fa-IR"), Lang::Fa);
        assert_eq!(lang_from_locale("fa_IR.UTF-8"), Lang::Fa);
        assert_eq!(lang_from_locale("en-US"), Lang::En);
        assert_eq!(lang_from_locale("fat"), Lang::En);
        assert_eq!(fmt_args("{} / {} / {}", &["a", "b", "c"]), "a / b / c");
        assert_eq!(fmt_args("no placeholder", &["a"]), "no placeholder");
    }
}
