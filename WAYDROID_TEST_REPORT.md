# Darky for Android — Waydroid Dual-Arch Test Report

- **Date:** 2026-12-27
- **Commit:** `c8e8e0b` (working tree also carries the PRoot Android seccomp fix + bootstrap probe strengthening; see `HANDOFF.md`)
- **Waydroid Info:** LineageOS 20 (`waydroid_x86_64` VANILLA / MAINLINE vendor, Android 13 / SDK 33); `waydroid status` → Session RUNNING, Container RUNNING, IP `192.168.240.112:5555`; `ro.product.cpu.abilist=x86_64,x86`; display `1920x1080` (rotated to portrait `1080x1920` via `user_rotation=1`); `adb` authorized as `shell` after `chmod 644` on `data/misc/adb/adb_keys`; host `qemu-aarch64-static` 11.1.4 installed at `~/.local/bin`.
- **Tested x86_64 APK:** `packaging/out/waydroid-test-x86_64.apk` SHA-256 `a12ff4f85efafbaeb5f5c087f53b9a198a1a318da3e3fbada88f141436815fbd` (PRoot seccomp patch `e41b9b6250b6b1b11605643ab1447ec0a96d7c4e1d077be194327a6c680c10d7`, runtime `darky-debian-13+r5.rr14+rootfs.a87c02…+runtime.951acada…`).
- **Built arm64-v8a APK:** `packaging/out/waydroid-test-arm64.apk` SHA-256 `6de3a0ed37935aa743d1ab8ef9d92de31aa76835bee7d029bae0b55c030dd00d` (host-side checks only; device blocked).

## Summary

| Suite | `x86_64` | `arm64-v8a` | Notes |
| --- | --- | --- | --- |
| 1. PKG | 4/4 | 3/4 | `x86_64` 4/4 PASS; `arm64-v8a` host-side PKG-01..03 PASS, PKG-04 BLOCKED (no ARM translation) |
| 2. BOOT | 4/4 | 0/4 | `x86_64` PASS on final rmdir-fix APK + strengthened probe; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| 3. CMD | 10/10 | 0/10 | `x86_64` PASS; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| 4. HLP | 12/12 | 0/12 | `x86_64` PASS; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| 5. VT | 6/8 | 0/8 | `x86_64` complete: VT-01/04/05/06/07/08 PASS, VT-02/03 FAIL; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| 6. TAB | 1/5 | 0/5 | `x86_64` in progress: TAB-01 PASS, TAB-02 FAIL (wheel scroll dead on Android); `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| 7. UX | 0/5 | 0/5 | `x86_64` PENDING; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| 8. OVL | 0/5 | 0/5 | `x86_64` PENDING; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| 9. SET | 0/4 | 0/4 | `x86_64` PENDING; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| 10. AND | 0/6 | 0/6 | `x86_64` PENDING; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| **Total** | **37/63** | **3/63** | 3 FAIL (VT-02, VT-03, TAB-02), 23 pending; arm64 device cases blocked |

## Detailed Results

| ID | `x86_64` | `arm64-v8a` | Evidence / Notes / Screenshot |
| --- | --- | --- | --- |
| PKG-01 | [x] PASS | [x] PASS | `zipalign -c -P 16 -v 4 <apk>` exit 0 (`Verification successful`); `apksigner verify --verbose` exit 0 (v2/v3 verified, 1 signer). Evidence `/tmp/opencode/waydroid-e2e/pkg-x86_64-rmdirfix.log`, `pkg-arm64-v8a-rmdirfix.log` |
| PKG-02 | [x] PASS | [x] PASS | `aapt2 dump badging`: `package: name='dev.darky.darky' versionCode='500' versionName='0.5.0'`; `targetSdkVersion:'36'`; `native-code: 'x86_64'` / `'arm64-v8a'` |
| PKG-03 | [x] PASS | [x] PASS | All ELF `PT_LOAD` `Align >= 0x4000` (0x4000): `libdarky_app.so` (3), `libdarky_proot.so` (3), `libdarky_proot_loader.so` (1), `libtalloc.so` (3), static `runtime.zip → bin/darky-helper` (3, x86-64 / aarch64). Rootfs manifest/runtime patch hash match final patch `e41b…` |
| PKG-04 | [x] PASS | [ ] BLOCKED | `x86_64`: cold `am start -W -n dev.darky.darky/.DarkyActivity` → `Status: ok`, `LaunchState: COLD`; pid alive; logcat no `FATAL EXCEPTION`/`SIGSEGV`/`UnsatisfiedLinkError` from `dev.darky.darky`; screenshots `PKG-04-launch.png`, `PKG-04.png`. `arm64-v8a`: BLOCKED: Waydroid ARM translation not installed (`ro.product.cpu.abilist=x86_64,x86`, no `arm64-v8a`) |
| BOOT-01 | [x] PASS | [ ] BLOCKED | Final APK clean install: frame capture shows `Setting up Linux` extraction modal then terminal; Back, `+` tap and `echo PWNED` typed during extraction blocked (modal stays, single clean `root` tab, no `PWNED`). Screenshots `BOOT-01.png`, `BOOT-01-blocking.png`, `BOOT-01-after-blocking.png`; frames `/tmp/opencode/waydroid-e2e/boot01-rmdirfix/` |
| BOOT-02 | [x] PASS | [ ] BLOCKED | Guest script: `.android-guest-ready`, `/etc/darky/rootfs-version` (`darky-debian-13+r5.rr14+rootfs.a87c02…+runtime.951acada…`), terminfo `darky-256color`/`darky`/`darky-truecolor`, `/usr/local/bin/darky` (ELF x86-64 static 415296 B), `/root/.bashrc`, `/root/.profile`, `99-darky`, and 21/21 helper symlinks → `darky` (`symlink_bad=0`). Evidence `/tmp/opencode/waydroid-e2e/boot02_final.out` |
| BOOT-03 | [x] PASS | [ ] BLOCKED | `.darky-proot-seccomp-ok` exists, `.darky-proot-seccomp-disabled` absent, `STALE_LOCK=NO`; default-acceleration sanity with strengthened probe: `mkdir_rc=0`, `access_rc=0`, `rmdir_rc=0`, `tput_rc=0` (256), `x86_64`. Evidence `/tmp/opencode/waydroid-e2e/boot02_final.out` |
| BOOT-04 | [x] PASS | [ ] BLOCKED | Planted corrupt `darky-rootfs-backup.zip` + `.darky-restore-requested`; relaunch → `Linux setup failed` modal with Retry + Cancel restore fully inside card in `en-US` (`BOOT-04-en-US.png`) and mirrored `fa-IR` (`BOOT-04-fa-IR.png`) with no clipping; tapped Cancel restore in both locales → `RESTORE_MARKER=ABSENT`, `READY_MARKER=PRESENT`, `CORRUPT_BACKUP=PRESENT`, clean shell (`BOOT-04-after-cancel.png`, `BOOT-04-after-cancel-fa.png`); logcat `invalid zip … Could not find EOCD` then setup ready |
| CMD-01 | [x] PASS | [ ] BLOCKED | `uname -m=x86_64`; `id=uid=0(root) gid=0(root)`; `TERM=darky-256color COLORTERM=truecolor HOME=/root LANG=C.UTF-8 TZ=UTC`; `tput colors=256` (`tput_rc=0`). Evidence `/tmp/opencode/waydroid-e2e/cmd01_04.out` |
| CMD-02 | [x] PASS | [ ] BLOCKED | `mkdir -p /root/t_ops/sub`; `seq 1 500 \| grep -c '^42$'` → `1`; tar.gz listed `t_ops/ t_ops/sub/ t_ops/count.txt`; `rc_false=1`, `rc_true=0`. Evidence `/tmp/opencode/waydroid-e2e/cmd01_04.out` |
| CMD-03 | [x] PASS | [ ] BLOCKED | Created `/root/پوشه تست/سلام دنیا`; `pwd` correct; tab title `سلام دنیا` clean (`CMD-03.png`). Enabled `restoreSession`; session snapshot saved cwd/title; force-stop/relaunch restored prompt and tab title at same Persian CWD (`CMD-03-restore.png`) |
| CMD-04 | [x] PASS | [ ] BLOCKED | Hardlinks `stat` `2 a.txt`, `2 b.txt`; no `.l2s.*` visible (`L2S_HIDDEN_OK`); `mv -n c.txt b.txt` keeps `v1`; `dup2(1,1) ret=1 errno=0`, `dup2(1,7) ret=7`, `POSIX::dup2(1,1) ret=1 errno=0`. Evidence `/tmp/opencode/waydroid-e2e/cmd01_04.out`, `cmd04_dup2.out` |
| CMD-05 | [x] PASS | [ ] BLOCKED | `sleep 30` + keybar Ctrl+C interrupted immediately (`^C`, no sleep process); Ctrl+Z → `[1]+ Stopped sleep 30`, `jobs` lists it (`CMD-05-jobs.png`), `kill %1` → `Terminated`; `stty ixon` + Ctrl+S shows orange `Output paused by Ctrl+S — Tap to resume (Ctrl+Q)` (`CMD-05-flow-paused.png`), Ctrl+Q hides (`CMD-05-flow-resumed.png`); `exit 0` → `logout` + `[process exited (0)]`, tab retained (`closeOnExit=false`, `CMD-05-exit0.png`) |
| CMD-06 | [x] PASS | [ ] BLOCKED | Appended `127.0.0.1 darky-custom.local` to `/etc/hosts`; `curl -fsSI https://deb.debian.org` → `HTTP/2 200` (`curl_pipe_rc=0`); force-stop/relaunch → `HOSTS_PERSIST=YES`. Evidence `/tmp/opencode/waydroid-e2e/cmd06.out`, `cmd06_check.out` |
| CMD-07 | [x] PASS | [ ] BLOCKED | `git init` + config + commit `1ba9476 init`, `git status --short` empty; `ssh -V` → `OpenSSH_10.0p2 Debian-7+deb13u4, OpenSSL 3.5.10`. Evidence `/tmp/opencode/waydroid-e2e/cmd07.out` |
| CMD-08 | [x] PASS | [ ] BLOCKED | `starship 1.22.1`; alternating `true`/`false` rc `0`/`1`; no Bash `PROMPT_COMMAND`/DEBUG trap errors; OSC 133 prompt gutter pills visible (`cmd08_osc133.png`). Evidence `/tmp/opencode/waydroid-e2e/cmd08.out` |
| CMD-09 | [x] PASS | [ ] BLOCKED | `/etc/apt/apt.conf.d/99-darky` contains `DPkg::Lock::Timeout "60";`; `apt-get update` fetched 10.2 MB rc 0; `tree` 2.2.1 installed/current; `dpkg --audit` rc 0; added `# darky-persist-check` to `/etc/apt/sources.list.d/debian.sources`, survived force-stop/relaunch (`SOURCES_PERSIST=YES`). Evidence `/tmp/opencode/waydroid-e2e/cmd09.out`, `cmd09_check.out` |
| CMD-10 | [x] PASS | [ ] BLOCKED | Ctrl+C during `darky install-pack dev` killed apt (`NO_APT`), prompt recovered, `darky version` → `0.5.0`; full pack rc 0 (fetched 9.375 MB / 30.1 MB installed): `rg 14.1.1`, `fd`/`fdfind 10.2.0`, `bat 0.25.0`, `jq 1.7`, `tmux 3.5a`, `htop 3.4.1`, `nano 8.4`, `less 668`, `zsh 5.9`, `fastfetch 2.40.4`. Evidence `/tmp/opencode/waydroid-e2e/cmd10-cancel.png`, `cmd10_full.out` |
| HLP-01 | [x] PASS | [ ] BLOCKED | `darky version` → `0.5.0` rc 0; `darky help` rc 0 with full command list. Evidence `/tmp/opencode/waydroid-e2e/hlp_core.out` |
| HLP-02 | [x] PASS | [ ] BLOCKED | `darky clipboard-set race-check-99` rc 0 then immediate `darky clipboard-get` → `race-check-99` rc 0 (`CLIPBOARD_ROUNDTRIP=OK`). Evidence `hlp_core.out` |
| HLP-03 | [x] PASS | [ ] BLOCKED | `darky toast "Hi"` rc 0 (toast visible), `darky dialog --title "T" "Msg"` rc 0 (native dialog shows title/message/OK), `darky vibrate 40` rc 0; no crash. Evidence `hlp03.out`, `HLP-03-dialog.png` |
| HLP-04 | [x] PASS | [ ] BLOCKED | Posted `--id n1 --urgency high "Title" "Body"` rc 0; `dumpsys notification` showed `pkg=dev.darky.darky id=13459 importance=4 channel=darky_msg_high` with title `Title`/text `Body`; `notification-cancel n1` rc 0 → gone from dumpsys, foreground `id=1001` stays. Evidence `hlp04_post.out`, `hlp04_cancel.out`, `dumpsys-n1*.txt` |
| HLP-05 | [x] PASS | [ ] BLOCKED | `battery-status` valid JSON (percentage 85, charging, ac, good, 35.0C, 3.600V) rc 0; `network-info` valid JSON (connected true, validated true, metered false, ethernet, vpn false) rc 0. Evidence `hlp_core.out` |
| HLP-06 | [x] PASS | [ ] BLOCKED | `wake-lock` rc 0 → `dumpsys power` shows `PARTIAL_WAKE_LOCK darky:wake-lock` (uid 10131); `wake-unlock` rc 0 → `Wake Locks: size=0` with REL event; `DarkyService` alive (`isForeground=true`, pid 9786), zero exceptions. Evidence `hlp06_*.txt` |
| HLP-07 | [x] PASS | [ ] BLOCKED | `open-url https://example.com` rc 0 opened `org.lineageos.jelly/.MainActivity`; `file:///etc/passwd` and `javascript:alert(1)` rejected rc 1 (`unsupported URL`). Evidence `hlp07.out`, `hlp07_after.png` |
| HLP-08 | [x] PASS | [ ] BLOCKED | `share --text hi`, `share /root/t.txt`, `share /tmp/t.txt` all rc 0; toast `Received file saved to /root/Downloads/1-t.txt`. Evidence `hlp08.out`, `HLP-08-share.png` |
| HLP-09 | [x] PASS | [ ] BLOCKED | `shared_prefs` absent in this build (target `shared_prefs/darky.xml` missing → `file not found` rc 1); direct share of app `files/config/darky/config.json` rc 1 (`file is outside shared storage`), traversal `/root/../data/.../config.json` rc 1, symlinks `/root/leak2.xml` (config) and `/root/leak.xml` (session.json) rc 1 (`file is outside shared storage`); no leak. Evidence `hlp_core.out`, `hlp09_more.out` |
| HLP-10 | [x] PASS | [ ] BLOCKED | `media-scan /sdcard/Download/test.txt` rc 0; `reload-settings` rc 0. Evidence `hlp_core.out` |
| HLP-11 | [x] PASS | [ ] BLOCKED | `rc-intent-enable extra-arg` rc 1 (usage error); `rc-intent-enable` rc 0 returned 32-char hex token `804d186dfa2def3e0fadb480fce4c7c9`; `rc-intent-disable` rc 0. Evidence `hlp_core.out` |
| HLP-12 | [x] PASS | [ ] BLOCKED | `rc ls` rc 0 (2 tabs); `rc launch` rc 0 created tab 2; `set-tab-title MyTab` rc 0; `send-text echo --title keep` rc 0 (`bytes:17`) executed and printed `--title keep` verbatim; `focus-tab --tab=abc` rejected rc 1 (unsupported subcommand) and `focus-window --tab=abc` rejected rc 1 (`invalid tab id`); `set-colors theme=purple` rc 0 wrote `theme:purple` preserving `mode:system`. Evidence `hlp_core.out`, `hlp_send.out`, `hlp12_verify.out`, `HLP-12.png` |
| VT-01 | [x] PASS | [ ] BLOCKED | DECRQSS `\eP$qm\e\\` returned 59 bytes with `0;1;3;4:3;7;9;53;38;2;255;128;0;48;2;1;2;3;58;5;196m` (indexed underline `58;5;196=OK`); screenshot shows 24-bit fg/bg, bold/dim/italic/strike/overline/reverse, curly/colored underlines (`VT-01.png`). Evidence `/tmp/opencode/waydroid-e2e/vt01b.out` |
| VT-02 | [ ] FAIL | [ ] BLOCKED | Procedural box-drawing shader breaks double junctions: `╬╩╦╠╣` gaps/missing crossing arms (`╬` rows 211–212 blank, horizontal rows `.## ##.`/`### ###`); mixed `╒╞╤╪` seams; blocks/braille/powerline render (`VT-02.png`, pixel dump in HANDOFF; root cause `box_coverage` in `shaders.rs`). `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| VT-03 | [ ] FAIL | [ ] BLOCKED | Persian words visually RTL (خوش دنیا سلام) and emoji cluster widths PASS (`ESC[1;3R` each 2 cols; `get-text` intact), combining mark col0 ignored (`ESC[1;1R`; `X` at col0); FAIL: colon displaced to far right by `rtl_run_mask` (`...سلام :`), long-press hit-test/highlight use logical cols (press over خوش copies `سلام`), and ZWJ family/skin-tone emoji render blank while flag renders. Evidence `vt03.out`, `VT-03.png`, `VT-03-select.png` |
| VT-04 | [x] PASS | [ ] BLOCKED | `x86_64`: DECSTBM scroll region clamps `ESC[1;6R` (row 1 col 6); ED2 clears wrapped + double-size content (`ED2_MARK`, `ESC[1;9R`); ED3 clears scrollback + resets wrap/size attrs (`get-text screen/all` only `ED3_MARK`); alt-screen rotation with nano active then exit restores reflowed primary lines and markers (`PRIMARY_TOP` 1 landscape / 2 portrait lines, `MARKER_ONE`/`MARKER_TWO` intact). Evidence `vt04.out`, `vt04_check.out`, `VT-04.png`, `VT-04-landscape.png` |
| VT-05 | [x] PASS | [ ] BLOCKED | `x86_64`: chunked Kitty PNG (`m=1` then `m=0`) renders red image; `q=1` first chunk alone emits zero `OK` bytes (`CHUNKED_OK_COUNT=0`); gapless `z=-1` animation alternates frames, app CPU 8–16% and RC latency 17–39 ms (no freeze), `d=f` clears; alt-screen `d=p/x/y/z/c` removes alt placement, primary image persists after alt exit; Sixel green 32×32 renders (1024 px); `OSC 66;s=2;BIG` scrolls into view on bottom row (`get-text` ends `BIG`). Evidence `vt05.out`, `vt05_anim.out`, screenshots `vt05_shot_*.png` |
| VT-06 | [x] PASS | [ ] BLOCKED | `x86_64`: `OSC 5522` `write;b64-mime` + `wdata` + empty `wdata;` stores `OSC5522_DATA_OK_42` (not MIME; sentinel overwritten); OSC 10/11 chain query replies base `f8f8/f8f8/f2f2` + `0b0b/0909/0f0f` → `#ff0000`/`#001122`; `?5h` reverse swaps reply and screen (bg `#ff0000` 1.35M px); OSC 110/111 under reverse resets to base_bg/base_fg; `?5l` restores normal base. Evidence `vt06.out`, `VT-06*.png` |
| VT-07 | [x] PASS | [ ] BLOCKED | `x86_64`: exact CSI 20/21t injection sequence → `FIONREAD=0`, raw TTY read timeout (`DD_RC=124`), captured 0 bytes written back to PTY; `echo INJECTED_FAIL` is only literal printable text after empty OSC 2 ST, never executed; after clear + prompt return screen has `HAS_INJECTED=0` and next script runs cleanly. Evidence `vt07.out`, `vt07_check.out`, `VT-07.png` |
| VT-08 | [x] PASS | [ ] BLOCKED | `x86_64`: `CSI ? u` baseline `ESC[?0u`; `CSI > 1 u` → `ESC[?1u`; `CSI < u` → `ESC[?0u`; keybar Shift + F3 → `\e[13;2~` (7 bytes); legacy flags=0 CapsLock/Media keys/F13 attempts → 0 bytes (no PUA); diag under flags=1 confirmed delivery as `ESC[57358u` CapsLock + media codes 57430/57432/57435/57436/57434/57433; F13 not deliverable on Android 13 (no KEYCODE_F13) but host unit test `keyboard_modes_and_legacy_functional_keys_avoid_raw_pua_output` PASS. Evidence `vt08.out`, `vt08_unit.log`, `VT-08-shift.png` |
| TAB-01 | [x] PASS | [ ] BLOCKED | `x86_64`: plus tap created 7 tabs; Command Palette `rename` + Gboard confirm renamed active tab to `RenamedTab`; closing tab running SIGHUP-immune `stubborn.sh` removed tab in ~37 ms (`GONE 1798377749980`, 6 tabs remain), `get-text` rc 0 in 11 ms with prompt, UI responsive. Evidence `tab01_*.png`, `tab01_measure.sh`, `TAB-01*.png`. `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| TAB-02 | [ ] FAIL | [ ] BLOCKED | `x86_64`: overflow `…` list on narrow `576x1024` listed 7 groups (`1-7/7`) while RC showed 9 panes (`group 1 = 3 panes`); touch-drag scrolled `1-1/6`→`2-2/6`; closing row `×` removed GroupSix (`1-6/6`; RC 8 panes/6 groups). FAIL: wheel scroll did nothing for `input roll` trackball/mouse/touchpad/touchscreen (pixel-identical post-drag); root cause `winit-android 0.31.0-beta.5` drops scroll/mouse `MotionAction`s (TODO mouse events, no `WindowEvent::MouseWheel`), so `App::handle_wheel` is dead on Android. Evidence `tab02_*.png`, `TAB-02*.png`. `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| TAB-03 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| TAB-04 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| TAB-05 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| UX-01 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| UX-02 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| UX-03 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| UX-04 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| UX-05 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| OVL-01 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| OVL-02 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| OVL-03 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| OVL-04 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| OVL-05 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| SET-01 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| SET-02 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| SET-03 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| SET-04 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| AND-01 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| AND-02 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| AND-03 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| AND-04 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| AND-05 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |
| AND-06 | [ ] PENDING | [ ] BLOCKED | `x86_64` not yet run; `arm64-v8a` BLOCKED: Waydroid ARM translation not installed |

## Failures & Environment Limitations

### Current environment limitation — `arm64-v8a` device pass

- **Status:** `BLOCKED: Waydroid ARM translation not installed` for device-side arm64 tests (`PKG-04`, all BOOT/CMD/HLP/VT/TAB/UX/OVL/SET/AND cases).
- **Evidence:** `adb shell getprop ro.product.cpu.abilist` → `x86_64,x86` (no `arm64-v8a`/`aarch64` translation libraries). The installed Waydroid image is the `waydroid_x86_64` VANILLA LineageOS 20 image.
- **Host-side checks completed:** both APKs built; `PKG-01`–`PKG-03` PASS for `arm64-v8a` (zipalign/apksigner/aapt2, all ELF `PT_LOAD` align `0x4000`, static helper `bin/darky-helper` aarch64). Host-side `qemu-aarch64-static` rootfs/helper verification is still pending.

### Resolved during test campaign — PRoot Android seccomp legacy-syscall defects (fixed in working tree)

- **Symptom 1 (`CMD-01`):** with default seccomp acceleration, guest legacy `mkdir(83)` / `access(21)` failed `EFAULT` (`mkdir(83) ret=-1 errno=14`), ncurses `tput colors` failed, while `*at` syscalls succeeded.
- **Root cause 1:** Android's outer seccomp SIGSYS rewrites legacy syscalls; PRoot's `PTRACE_EVENT_SECCOMP` handler with `flags==0` called `translate_syscall()` again on entry, treating it as sysexit and pre-populating `-ENOSYS`.
- **Fix 1:** in `packaging/android-runtime/patches/proot-android-seccomp.patch`, both `<4.8` and `>=4.8` `PTRACE_EVENT_SECCOMP` handlers only call `translate_syscall()` when `IS_IN_SYSENTER(tracee)`; otherwise resume with `PTRACE_SYSCALL`.
- **Symptom 2 (`BOOT-02` fixed build):** `mkdir`/`access` passed but `rmdir(84)` returned `EINVAL` (`rmdir: failed to remove …: Invalid argument`).
- **Root cause 2:** rewritten target `unlinkat(263, AT_REMOVEDIR)` is a PRoot `FILTER_SYSEXIT` syscall; entry translation set `tracee->status=1`, then the `PTRACE_EVENT_SECCOMP` event fell through to sysexit handling and returned `-EINVAL`.
- **Fix 2:** when `flags & FILTER_SYSEXIT` and `tracee->status > 0`, set `restart_how = PTRACE_SYSCALL`, `sysexit_pending = true`, and break so the replacement syscall executes to its real exit. Strengthened bootstrap probe in `crates/darky-app/src/android/bootstrap.rs` to require `mkdir` + `[ -r ]` + `rmdir`.
- **Final verification:** final APK (`a12ff4f8…`, patch `e41b9b62…`) revalidated on device: `BOOT-01..04` PASS, `mkdir_rc=0 access_rc=0 rmdir_rc=0 tput_rc=0` under default seccomp acceleration; `CMD-01..10` all PASS. Logs in `/tmp/opencode/waydroid-e2e/` and `HANDOFF.md`.
