
---

## 📌 به‌روزرسانی فاز ۴ — Tasks 4.2، 4.3 و 4.4 (Fallback fonts / BiDi / Background + Kawase blur) — ۲۳ دسامبر ۲۰۲۶

**وضعیت کلی:** فاز ۴ کامل شد. فونت‌های fallback اندروید از `/system/fonts` و پوشه‌های vendor با سقف حجم/تعداد بارگذاری می‌شوند، متن فارسی چندکلمه‌ای در سطح خط BiDi می‌شود، و تصویر پس‌زمینه با blur دوطرفهٔ Kawase رندر می‌شود. آخرین بررسی: `~/.cargo/bin/cargo test --offline --workspace` همه پاس (darky: 72، darky-render: 30، darky-core: 12، darky-term: 6 unit + 85 emulator)؛ `cargo check --offline --lib -p darky` برای `x86_64-linux-android` و `aarch64-linux-android` موفق؛ APK دیباگ با `scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk` ساخته شد. هیچ commit/push/download/upload انجام نشد و فایل‌های dirty قبلی حفظ شدند.

### ✅ انجام‌شده در این بخش

1. **`crates/darky-render/src/fonts.rs` (جدید) و `renderer.rs`**
   - پوشه‌های `ANDROID_FONT_DIRS`: `/system/fonts`، `/system_ext/fonts`، `/product/fonts`، `/vendor/fonts`، `/odm/fonts`.
   - فیلتر پسوند (`ttf/otf/ttc/otc`)، رد کردن symlink/فایل خالی، سقف ۴۸MiB برای هر فایل، ۹۶MiB مجموع و ۳۲ فایل، مرتب‌سازی اولویت: Emoji → CJK/Droid/Fallback → Nerd/Symbol/Powerline → Arabic/Naskh/Vazir → سایر.
   - `OrderedFallback` (trait `Fallback` در cosmic-text) خانواده‌های fallback را با ترتیب Vazirmatn، Emoji، CJK، Nerd/Symbol، Arabic و بقیه به موتور shaping می‌دهد.
   - `android_font_system()` فونت‌های embed شده (JetBrains Mono + Vazirmatn) را لود می‌کند، فونت‌های سیستمی را اضافه می‌کند و `FontSystem::new_with_locale_and_db_and_fallback` می‌سازد؛ `renderer::create_font_system()` روی اندروید از آن استفاده می‌کند.
   - وابستگی `unicode-script = "0.5"` به `darky-render` اضافه شد.

2. **BiDi در `crates/darky-app/src/ui.rs`**
   - وابستگی `unicode-bidi = "0.3"` به `darky-app` اضافه شد.
   - `rtl_run_mask()` با `BidiInfo` جهت خط را تشخیص می‌دهد؛ حروف RTL، اعداد، فاصله‌های داخلی و علائم مجاور را در یک run واحد `RunKind::Rtl` قرار می‌دهد و حروف قوی LTR یا فاصله‌های ابتدا/انتها را جدا نگه می‌دارد.
   - `draw_terminal` ماسک را در سطح هر خط محاسبه می‌کند و سلول‌های داخل run (از جمله space) در همان run شکل می‌گیرند تا کلمات فارسی جابه‌جا نشوند.
   - سه تست جدید برای عبارت‌های RTL چندکلمه‌ای، پیشوند/پسوند LTR و ارقام/علائم/اسپیسر مخفی.

3. **پس‌زمینه و Kawase blur**
   - `Config` در `theme.rs`: فیلدهای `background_image` (`backgroundImage`) و `background_blur` (`backgroundBlur` با clamp به `0..=1`)، serialize/deserialize و تست roundtrip.
   - شیدرهای `KAWASE_WGSL` (down/up دوطرفه) و `BACKGROUND_WGSL` (cover crop، ماسک گوشهٔ گرد، خروجی premultiplied) در `shaders.rs` با تست اعتبارسنجی naga 30.
   - `renderer.rs`: `upload_background` با کش generation، `clear_background`، زنجیرهٔ بافت‌های blur تا ۶ سطح، پایپلاین‌های `background`/`kawase_down`/`kawase_up`، اجرای passهای blur پیش از offscreen و رسم پس‌زمینه پشت quadها.
   - `darky-app`: `decode_background_png` با سقف ابعاد ۸۱۹۲ و ۶۴MiB، `sync_background()` هنگام تغییر مسیر کانفیگ، آپلود/آزادسازی RAM پس از upload، پشتیبانی از نمایش پس‌زمینه روی سطح opaque با شفافیت کوادها، اسلایدر «ماتی پس‌زمینه» در تنظیمات و رشته‌های EN/FA.
   - تست‌های جدید: سطوح blur و ابعاد زنجیرهٔ Kawase، و دیکود PNG پس‌زمینه.

### قدم بعدی
- **Phase 5:** OSC 133 hooks، exit-code gutter و output actions (طبق `HANDOFF.md` قبلی).

---

## 📌 به‌روزرسانی فاز ۴ — Task 4.1 (Procedural GPU glyphs + Sine Undercurl) — ۲۳ دسامبر ۲۰۲۶

**وضعیت کلی:** Task 4.1 کامل شد. Box-Drawing، Block Elements، Braille، Powerline و Smooth Sine Undercurl حالا به‌صورت procedural در شیدر quad روی GPU رندر می‌شوند و به فونت وابسته نیستند. آخرین بررسی: `~/.cargo/bin/cargo test --offline --workspace` همه پاس؛ `cargo check --offline --lib -p darky` برای `x86_64-linux-android` و `aarch64-linux-android` موفق؛ APK دیباگ با `scripts/build-android.sh` ساخته شد. هیچ commit/push/download/upload انجام نشد و فایل‌های dirty قبلی حفظ شدند.

### ✅ انجام‌شده در این بخش

1. **`crates/darky-render/src/procedural.rs` (جدید)**
   - `ProceduralKind` (`BoxDrawing`/`Block`/`Braille`/`Powerline`/`Undercurl`) و `ProceduralGlyph`.
   - طبقه‌بندی بازه‌های `U+2500..=U+257F` (Box Drawing)، `U+2580..=U+259F` (Block Elements)، `U+2800..=U+28FF` (Braille) و `U+E0B0..=U+E0B3` (Powerline).
   - جدول ۱۲۸تایی descriptor برای بازوهای light/heavy/double و تعداد dash (بدون نیاز به فونت).

2. **`crates/darky-render/src/scene.rs` و `lib.rs`**
   - افزودن فیلدهای `procedural` و `pattern` به `Quad` به‌همراه builder `Quad::procedural(kind, pattern)`.
   - exportهای `procedural_glyph`، `undercurl_pattern`، `ProceduralKind` و `ProceduralGlyph`.

3. **`crates/darky-render/src/renderer.rs`**
   - افزودن `pattern: [f32; 4]` به `QuadInstance` و vertex attribute جدید (`offset 80`, location 6) و انتقال kind در `params.w`.

4. **`crates/darky-render/src/shaders.rs`**
   - بازنویسی `QUAD_WGSL` برای پشتیبانی از kindهای procedural:
     - **Box Drawing:** خطوط light/heavy/double با اتصال صحیح گوشه‌ها، dashهای double/triple/quadruple، arcهای گرد `U+256D..=U+2570` و diagonalها `U+2571..=U+2573`.
     - **Block Elements:** نیم‌بلوک‌ها، یک‌هشتم/یک‌چهارم/سه‌چهارم/هفت‌هشتم، ربع‌ها و shadeها با alpha 0.25/0.5/0.75.
     - **Braille:** ۸ نقطه با نقشه‌بیت استاندارد U+2800..U+28FF و anti-aliasing.
     - **Powerline:** مثلث‌های راست/چپ توپر (`E0B0`/`E0B2`) و outline (`E0B1`/`E0B3`).
     - **Undercurl:** موج سینوسی پیوسته و anti-aliased با slope correction به‌جای قطعات شکسته.
   - تست‌های جدید: اعتبارسنجی همه شیدرها با `wgpu::naga` (parse + validate) و بررسی وجود مسیرهای procedural.

5. **`crates/darky-app/src/ui.rs`**
   - در `draw_terminal`، سلول‌های procedural قبل از متن شناسایی و به‌صورت quad روی GPU رسم می‌شوند؛ رنگ fg/selection/reverse/dim و block cursor حفظ می‌شود و clip سلول اعمال می‌شود.
   - `UnderlineStyle::Curly` حالا یک undercurl سینوسی procedural واحد با clip ردیف تولید می‌کند.

### تست‌ها و بررسی نهایی
- `~/.cargo/bin/cargo test --offline --workspace` → همه پاس (darky-render: 24 تست شامل 3 تست procedural، 2 تست شیدر، 1 تست renderer و 1 تست scene).
- `~/.cargo/bin/cargo check --offline --lib -p darky --target x86_64-linux-android` → موفق.
- `~/.cargo/bin/cargo check --offline --lib -p darky --target aarch64-linux-android` → موفق.
- `bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk` → APK ساخته شد.

### قدم بعدی
- **Phase 4 / Task 4.2:** فونت‌های fallback اندروید (Nerd Font/Emoji/CJK/`/system/fonts`) و سپس Task 4.3 BiDi و Task 4.4 پس‌زمینه/Kawase blur.

---

## 📌 به‌روزرسانی فاز ۲ (Sixel + Kitty Graphics) — ۲۳ دسامبر ۲۰۲۶

**وضعیت کلی:** فاز ۲ (Sixel + Kitty Graphics) و فاز ۳ (Tasks 3.1–3.3) کامل شده‌اند؛ رندر UI برای placeholder/relative placement و همه تست‌های integration فاز ۲ اضافه و پاس شده‌اند. آخرین بررسی: `~/.cargo/bin/cargo test --offline --workspace` همه پاس؛ `cargo check --offline --lib -p darky` برای `x86_64-linux-android` و `aarch64-linux-android` موفق؛ APK دیباگ با `scripts/build-android.sh` ساخته شد. هیچ commit/push/download/upload انجام نشد و فایل‌های dirty قبلی حفظ شدند.

### ✅ انجام‌شده در این بخش

1. **`crates/darky-term/Cargo.toml`**
   - وابستگی `flate2 = { version = "1", default-features = false, features = ["rust_backend"] }` اضافه شد (offline سازگار).

2. **`crates/darky-term/src/lib.rs`**
   - ماژول‌ها و exportهای `sixel` و `placeholder` اضافه شدند:
     `SixelImage`, `decode_sixel`, `PlaceholderInfo`, `PlaceholderCell`, `decode_placeholder_cell`, `decode_placeholder_cell_in_run` و exportهای animation/placement.

3. **`crates/darky-term/src/sixel.rs`**
   - دیکودر Sixel (پارامترهای `Pa/Pb/Ph`، raster attributes `"`، RGB `#Pc;2;r;g;b` و HLS `#Pc;1;h;l;s`، RLE `!Pn<ch>`، `$`، `-`، bitmask، پس‌زمینه شفاف/غیرشفاف، سقف ابعاد 4096 و 64MiB).
   - باگ مهم parser رنگ (جاافتادن `;` بعد از mode) رفع شد.
   - تست‌های unit RGB/RLE/transparency، HLS/opaque background و raster attributes/size cap اضافه/اصلاح شدند و پاس می‌شوند.

4. **`crates/darky-term/src/placeholder.rs`**
   - جدول ۲۹۷ diacritic حفظ شد.
   - دیکود `U+10EEEE` با استخراج image id از fg، placement id از underline و row/col/MSB از diacritics.
   - پیاده‌سازی `PlaceholderCell` و `decode_placeholder_cell_in_run` برای قوانین inheritance از سلول قبلی (حذف row/col/MSB و شرط‌های رنگ/ستون).
   - تست‌های unit برای دیکود پایه و inheritance اضافه شد و پاس می‌شوند.

5. **`crates/darky-term/src/terminal.rs`**
   - پردازش DCS Sixel (`...q...`) در `dcs_dispatch` و افزودن placement خام via `graphics.insert_raw_placement`.
   - به‌روزرسانی cursor با رعایت `?8452` (`sixel_scrolling=false`: رفتن به خط زیر تصویر با scroll در صورت نیاز؛ `true`: سمت راست تصویر در آخرین خط).
   - افزودن `b'S'` در `csi_private` برای XTSMGRAPHICS: `CSI ? 1 ... S` پاسخ `\x1b[?1;0;256S` و `CSI ? 2 ... S` پاسخ geometry با `screen_px`.

6. **`crates/darky-term/src/kitty_graphics.rs`**
   - خارجی‌خوانی `t=f`/`t=t`/`t=s` با mock hook `path_resolver`، بررسی `tty-graphics-protocol` برای `t=t`، اعتبارسنجی نام `t=s`، canonicalize/بررسی regular file/محدود کردن مسیر host به roots مجاز (`/tmp`, `/dev/shm`, `/root`, `/sdcard`, `$HOME`/TMPDIR و envهای Android)، حذف فایل temp بعد از خواندن موفق، پشتیبانی `S=`/`O=`.
   - `o=z` با `ZlibDecoder` و سقف خروجی `MAX_IMAGE_BYTES` برای مقابله با zip bomb.
   - relative placements: اصلاح `P`/`Q` (قبلاً swap بودند)، غیرفعال‌کردن حرکت cursor برای relative، اعتبارسنجی parent/cycle/depth و cascade حذف فرزندان در `prune_orphan_relatives`.
   - delete selectors `a/A`, `i/I`, `n/N`, `p/P`, `q/Q`, `r/R`, `x/X`, `y/Y`, `z/Z`, `f/F`, `c/C` با رفتار virtual placement طبق مستندات محلی، و آزادسازی uppercase فقط وقتی image placement دیگری ندارد.
   - بازنویسی animation:
     - افزودن فیلدهای عمومی `root_pixels`, `root_gap_ms`, `displayed_frame`, `loading_next_tick` به `Image` (برای حفظ root frame و management وضعیت loading).
     - `a=f` با پشتیبانی rectangle (`x,y,w,h`), `X` compose mode, `Y` RGBA background, `c` source frame, `r` edit frame, `z` gap (شامل gapless منفی).
     - `a=a` با `s=1/2/3`, `v`, `c`, `r+z` و state `Stopped/Loading/Running`.
     - `a=c` با source/dest frame, `w,h,X,Y,x,y,C`, بررسی bounds و overlap.
     - `advance_animations(now)` و `next_animation_deadline()`.
   - توجه: فیلدهای جدید `Image` باعث شد literalهای `Image` در app هم به‌روزرسانی شوند (زیر).

7. **`crates/darky-core/src/pty.rs` و `crates/darky-app/src/android.rs`**
   - ساخت `<host_tmp>/shm` با mode `0o700` در Android environment.
   - افزودن `dev/shm` به `apply_runtime_overrides`.
   - bind کردن `<host_tmp>/shm` به `/dev/shm` در `android_guest_bind_args`.
   - نگاشت `/dev/shm` به `<host_tmp>/shm` در `guest_to_host`.

8. **`crates/darky-app/src/lib.rs`**
   - تنظیم `terminal.graphics.path_resolver = Some(Box::new(|path| Some(darky_core::pty::guest_to_host(path))))` هنگام ساخت tab.
   - در `about_to_wait`: فراخوانی `advance_animations(now)` برای همه tabها، درخواست redraw در صورت تغییر، و افزودن `next_animation_deadline()` به `wake`.
   - به‌روزرسانی literalهای `Image` (همراه با `crates/darky-app/src/icons.rs`) برای فیلدهای جدید animation.

### ✅ تکمیل فاز ۲ (UI rendering + تست‌های integration)

1. **UI rendering در `crates/darky-app/src/ui.rs`:**
   - `FrameBuilder::draw_terminal` حالا `collect_placeholders` + `resolve_placement_origin` را صدا می‌زند: placementهای relative به‌صورت بازگشتی نسبت به parent (از جمله parent مجازی بر اساس min موقعیت placeholderها) resolve می‌شوند.
   - اسکن سلول‌های `U+10EEEE` با `decode_placeholder_cell_in_run` و inheritance انجام می‌شود؛ سلول‌های contiguous با UV دقیق در `ImageDraw` merge می‌شوند.
   - `placement.virtual_placeholder` از رسم مستقیم کنار گذاشته شده و سلول‌های placeholder از رندر متن/underline معمولی حذف شده‌اند.

2. **تست‌های Phase 2 در `crates/darky-term/tests/emulator.rs`:**
   - `sixel_decodes_to_placement_and_reports_xtsmgraphics`
   - `kitty_external_file_and_shm_transmit_with_mock_resolver` (شامل رد traversal و unlink فایل temp/shm)
   - `kitty_zlib_payload_decodes_and_rejects_bad_stream`
   - `kitty_animation_frames_advance_with_gap`
   - `kitty_unicode_placeholders_and_relative_placements`
   - `kitty_png_grayscale_quota_enforced` و دیگر تست‌های delete/crop/scope.

3. **بررسی و پاکسازی نهایی (اجرا شد):**
   - `~/.cargo/bin/cargo test --offline --workspace` → همه پاس (darky-term: ۸۵ تست emulator).
   - `~/.cargo/bin/cargo check --offline --lib -p darky --target x86_64-linux-android` → موفق.
   - `~/.cargo/bin/cargo check --offline --lib -p darky --target aarch64-linux-android` → موفق.
   - `bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk` → APK ساخته و امضا شد.
   - هشدارهای unused import / dead_code در `darky-app` پاک شدند.
   - حفظ وضعیت dirty و انجام ندادن commit/push بدون اجازه صریح کاربر.

---

## Phase 3 (Tasks 3.1 / 3.2 / 3.3) — تکمیل‌شده

**وضعیت کلی blueprint:** فازهای ۱، ۲ و ۳ کامل هستند. فازهای ۴ تا ۱۰ (Tasks 4.1 تا 9.3 و چک‌لیست نهایی Phase 10) هنوز پیاده‌سازی نشده‌اند و قدم بعدی Task 4.1 است.

### Task 3.1 — Kitty keyboard
- کیبورد Kitty با فرم‌های canonical (Final/Tilde، F3 ویژه، `:event` report-events، modifier lock، media/menu/print keys) در `darky-term` تکمیل شد.
- `named_to_kitty(key, location)` برای تفکیک چپ/راست و App `handle_key` برای ارسال modifier-only keyها در حالت `KITTY_KB_ALL_KEYS`.

### Task 3.2 — OSC 52 read / buffers / OSC 5522 MIME clipboard
- `darky-term`: `ClipboardRequest::{Write,Read}` و `MimeClipboardRequest::{Write,Read}`، پارس OSC 52 با sanitize targetها (`c p s 0..7`) و سقف صف/اندازه، و پارس OSC 5522 (`write/read/wdata/rdata`، chunking با `len`/`f`/`data=`، MIME).
- `darky-render::theme::Config`: افزودن `osc52_read_policy` (`off` پیش‌فرض / `ask` / `on`) با serialize/deserialize (`osc52ReadPolicy`).
- `darky-app`: `virtual_primary`، `cut_buffers[8]`، `mime_clipboard`، مسیر `c` به کلیپ‌بورد سیستم، `p/s` به PRIMARY مجازی، `0..7` به cut bufferها؛ سیاست خواندن off/ask/on و ارسال پاسخ `OSC 52`/`OSC 5522 rdata` به PTY؛ مودال تأیید خواندن کلیپ‌بورد + ردیف تنظیمات + رشته‌های EN/FA.
- Android: `DarkyClipboardProvider` (ContentProvider فقط‌خواندنی برای `clip.png`)، ثبت provider در manifest، `DarkyActivity.clipboardStoreImage(byte[])`، و JNI wrapper `android::clipboard_store_image`.

### Task 3.3 — OSC 66 & Full OSC 99
- `darky-term`: افزودن `TextScaleMeta` و فیلد `Cell::scale_meta`؛ پارس OSC 66 با `s/w/n/d/v/h`، تخصیص بلوک `span_cols x span_rows` در cursor، سلول origin + سلول‌های spacer پوششی، advance cursor و سازگاری با normalize/reflow.
- `darky-app/ui.rs`: رندر سلول origin با `font_size = font_px * (scale*num/den)`، alignment افقی/عمودی و clip به مستطیل چندسلولی.
- OSC 99 کامل: `e=1` base64، `u=0|1|2`، `a=focus|report`، `c=1`، `o=always|unfocused|invisible`، `p=close/alive/?`، پاسخ capability برای `p=?`، و `NotificationEvent` شامل متادیتا (سازگار با `take_notifications` قبلی).
- App: فیلتر occasion بر اساس focus، نگاشت notification id به tab، `notification_clicked` برای فوکوس تب و نوشتن `\x1b]99;i={id};\x1b\\` به PTY.
- Android: کانال‌های `darky_msg_low/default/high`، Intent extra برای notification id، `DarkyActivity.nativeOnNotificationClicked(String)` و JNI export در Rust با صف thread-safe + proxy wake؛ `postSessionNotificationRich`.

### تست‌ها
- `~/.cargo/bin/cargo test --offline --workspace` → همه پاس (darky-term: 85 emulator، darky: 68 تست).
- `~/.cargo/bin/cargo check --offline --lib -p darky --target x86_64-linux-android` → موفق.
- `~/.cargo/bin/cargo check --offline --lib -p darky --target aarch64-linux-android` → موفق.
- `bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk` → APK ساخته و امضا شد.

### کارهای باقی‌مانده (فازهای ۴ تا ۱۰)
- **Phase 4:** نزدیک‌ترین کار بعدی — Task 4.1 (Procedural GPU Box-Drawing/Block/Braille/Powerline + Smooth Sine Undercurl)، سپس 4.2 فونت‌های fallback اندروید، 4.3 BiDi، 4.4 پس‌زمینه/Kawase blur.
- **Phase 5:** OSC 133 hooks، exit-code gutter و output actions.
- **Phase 6:** profiles/OSC 50، broadcast input، monitors، read-only/tab colors/flow-control.
- **Phase 7:** pane zoom/swap/rotate/equalize، block selection/word_chars، hints/long-press، search/export.
- **Phase 8:** quick commands/SSH manager، unicode/emoji picker.
- **Phase 9:** remote control protocol، Android share/pick/ZModem/OSC 22/10t، keybar.
- **Phase 10:** چک‌لیست نهایی regression/verification.

**قوانین حفظ‌شده:** هیچ commit/push/download/upload بدون اجازه صریح کاربر انجام نشده؛ وضعیت dirty حفظ شد؛ GLES/Naga 30 و عدم استفاده از Gradle/Java UI رعایت شد.
