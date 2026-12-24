# بررسی فنی، تحلیل رقبا و نقشه راه توسعه Darky for Android (v0.4.0)

- **مبنای بررسی:** سورس‌کد موجود در Google Drive (`Darky-Android-code-txt`، نسخه 0.4.0، کامیت `6125b6e` در وضعیت dirty، ۵۵ فایل متنی شامل `darky-app`، `darky-core`، `darky-term`، `darky-render`، `packaging/`، `scripts/` و `.github/workflows/`).
- **تاریخ بررسی:** دسامبر ۲۰۲۶ (دی ۱۴۰۵)
- **پلتفرم هدف:** Android (`aarch64` / `arm64-v8a` و `x86_64`) با `minSdk=26` و `targetSdk=30`

---

## ۱. نمای کلی معماری فعلی پروژه

Darky for Android یک پورت مستقل و بدون Gradle و بدون کد Java/Kotlin است که مستقیماً از طریق `android.app.NativeActivity` و `android-activity` فایل `libdarky_app.so` را بارگذاری می‌کند و روی یک هستهٔ کاملاً Rust بنا شده است:

- **`crates/darky-term`:** امولیتور VT بومی شامل پارسر بایتی (`parser.rs`)، گرید و scrollback (`grid.rs`)، رنگ/صفت/سلول (`color.rs`)، موتور پروتکل Kitty Keyboard و OSC/DCS/APC (`terminal.rs`) و پروتکل Kitty Graphics (`kitty_graphics.rs`).
- **`crates/darky-render`:** رندرر GPU مبتنی بر wgpu 30 و glyphon 0.12 (پچ‌شده برای حذف `@invariant` از `gl_FragCoord` در GLES)، سه پایپ‌لاین WGSL (`quad`، `image`، `composite`) و فونت‌های تعبیه‌شده JetBrains Mono و Vazirmatn.
- **`crates/darky-core`:** مدیریت PTY از طریق `portable-pty`، تنظیمات و ذخیرهٔ اتمی `config.json`/`session.json`، ترجمهٔ مسیرهای host/guest و ساخت آرگومان‌ها و محیط اجرای proot.
- **`crates/darky-app`:** حلقهٔ رویداد winit (`=0.31.0-beta.5`)، چسب اندروید (`android.rs` شامل JNI کلیپ‌بورد، DNS، storage، wake-lock، باز کردن URL و سرور سوکت Unix)، واسط گرافیکی بومی (`ui.rs`)، تم و ظاهر (`appearance.rs`)، دوزبانه‌سازی انگلیسی/فارسی RTL (`i18n.rs`) و نصب شل/Starship (`integrations.rs`).
- **محیط مهمان (Guest):** ایمیج پین‌شده `debian:13-slim` (trixie) همراه با بسته‌های پایه (`bash`, `coreutils`, `apt`, `ca-certificates`, `debian-archive-keyring`, `curl`, `git`, `less`, `nano`, `procps`)، باینری proot 5.4.0 پچ‌شده، talloc 2.4.3، libandroid-shmem 0.5 و هِلپر استاتیک C (`/usr/local/bin/darky`) روی سوکت `/run/darky/am.sock`.
- **بسته‌بندی و CI:** اسکریپت‌های `build-android.sh`، `build-android-runtime.sh`، `build-android-helper.sh` و `android-rootfs.py` با بیلد دوگانه `arm64-v8a` و `x86_64` در GitHub Actions (`android-release.yml`).

---

## ۲. مقایسه جامع با Termux و پروژه‌های مشابه در ۲۰۲۶

جدول زیر جایگاه فعلی Darky را در برابر رقبای اصلی اندروید نشان می‌دهد (وضعیت پروژه‌ها بر اساس داده‌های سال ۲۰۲۶ است):

| ویژگی / پروژه | Darky Android (v0.4.0) | Termux (F-Droid / GitHub) | UserLAnd | Andronix / AnLinux | Android Linux Terminal (AVF) | Acode / PocketCode | ConnectBot / Termius / TermAI |
|---|---|---|---|---|---|---|---|
| معماری اجرا | Rust NativeActivity + Debian 13 روی proot | Android Java/Kotlin + بسته‌های بومی bionic + proot-distro | اپ مستقل + PRoot | اسکریپت نصب توزیع روی Termux | ماشین مجازی واقعی Debian 13 با AVF (کرنل ۶.۱۲) | ادیتور/IDE + شل (apk روی Alpine PRoot یا BusyBox) | کلاینت SSH اختصاصی |
| سرعت اجرای دستورها | کندتر (سربار proot به‌علاوهٔ `PROOT_NO_SECCOMP=1`) | نزدیک به بومی (بسته‌های bionic؛ حدود ۴۴٪ سریع‌تر از PRoot در بنچمارک‌ها) | سربار PRoot | سربار PRoot (توزیع مهمان) | نزدیک به بومی (مجازی‌سازی سخت‌افزاری، فقط دستگاه‌های دارای AVF) | متوسط/سریع بسته به ابزار | نامربوط (اجرای سرور راه‌دور) |
| رندرر گرافیکی | GPU بومی (wgpu + GLES + glyphon) | Canvas اندروید (`drawTextRun`) | ترمینال متنی / VNC | وابسته به Termux + VNC | صفحه وب/VM + virtio-gpu (در دستگاه‌های منتخب مثل Pixel 10 Pro) | WebView / UI اندروید | UI بومی / SSH |
| پروتکل‌های مدرن VT | Kitty Graphics، Kitty Keyboard، Synchronized Output، OSC 7/8/52/133، DECSLRM، CSI pixel reporting، SGR/colon params، APC parse/ignore (بدون رندر گرافیک Kitty) | پایه | وابسته به Termux | پایه | محدود | در PocketCode خط‌به‌خط | تمرکز روی SSH |
| پشتیبانی از GUI لینوکس | ❌ ندارد | ✅ Termux:X11 + Zink/Turnip شتاب سخت‌افزاری | ✅ از طریق VNC | ✅ از طریق VNC | ✅ weston داخلی و میزکار XFCE/LXQt/MATE | ❌ ندارد | ❌ ندارد |
| دسترسی به API دستگاه | پایه (فقط URL، کلیپ‌بورد، storage، wake-lock) | بسیار گسترده (Termux:API با بیش از ده‌ها دستور سیستمی) | محدود | وابسته به Termux | محدود (کنترل پورت، حافظه، رزولوشن، Keep awake) | فایل‌سیستم/IDE | مدیریت کلید/SFTP/Tailscale (در TermAI) |
| مدیریت سشن در پس‌زمینه | فقط `PARTIAL_WAKE_LOCK` (بدون Foreground Service) | Foreground Service + نوتیفیکیشن + WakeLock + هشدار بهینه‌سازی باتری | سرویس پس‌زمینه | وابسته به Termux | تایمر Keep awake داخلی (در Android 17 تا ۱ روز) | استاندارد IDE | اتصال پایدار و Reconnect خودکار |
| نوار کلیدهای اضافی و ورودی | ۱ ردیف ثابت ۱۱ کلیدی + Ctrl/Alt چسبان | قابل سفارشی‌سازی چندردیفه (`termux.properties`) + دکمه‌های Volume به‌عنوان Ctrl/Fn | کلیدهای پایه | وابسته به Termux | کیبورد سیستم | نوار کدنویسی IDE | نوار کلید اختصاصی SSH |
| پشتیبانی از SSH / SFTP | فقط از طریق `apt-get install openssh-client` | `pkg install openssh` (CLI) | SSH داخلی برای اتصال به rootfs | وابسته به Termux | `sudo apt install ssh` | SFTP دوپنلی در PocketCode | هاست‌های ذخیره‌شده، Keystore، SFTP، Port Forwarding |
| سازگاری با Play Store / صفحه ۱۶KB | `targetSdk=30`، بسته‌بندی proot/loader/talloc به‌صورت native lib و `zipalign -P 16` | نسخه رسمی F-Droid/GitHub با `targetSdk=28` + فورک جداگانه `termux-play-store` | عرضه در Play Store / F-Droid | عرضه در Play Store | داخلی سیستم‌عامل (Android 16/17) | عرضه در Play Store | عرضه در Google Play |
| پشتیبانی بومی فارسی / RTL | ✅ UI فارسی کامل RTL + فونت Vazirmatn تعبیه‌شده | ❌ UI انگلیسی، نمایش پایه LTR | ❌ | ❌ | ❌ | محدود | ❌ |

> **نکتهٔ مهم در مورد Termux (۲۰۲۶):** از سال ۲۰۲۶ دو خط انتشار مجزا در جریان است: مخزن اصلی (`termux/termux-app` روی F-Droid/GitHub با پشتیبانی کامل پلاگین‌ها و `v0.119.0-beta.x`) و فورک `termux-play-store` که برای تطبیق با سیاست‌های Google Play برخی ابزارهای Termux:API را مستقیماً داخل خود اپ گنجانده است. همچنین پروژهٔ JuiceSSH در دسامبر ۲۰۲۵ از Google Play حذف شده و کاربران بیشتری به سمت Termux و کلاینت‌های مدرن مثل ConnectBot، Termius و TermAI حرکت کرده‌اند.

---

## ۳. چیزهایی که همین الان در Darky هست (و نقاط قوت واقعی پروژه)

Darky Android در چند حوزهٔ کلیدی پایه‌ریزی مهندسی بسیار خوبی دارد و حتی از بعضی رقبای معروف جلوتر است:

- **معماری یک‌پارچهٔ Rust بدون Gradle:** استفاده از NativeActivity، کامپایل مستقیم با NDK clang و `aapt2`/`zipalign`/`apksigner`، بیلد را کاملاً مستقل، قابل‌تکرار (reproducible) و سبک نگه می‌دارد.
- **رندر GPU واقعی و مدرن:** پایپ‌لاین wgpu 30 + glyphon 0.12 با کش شکل‌دهی متن (shaped)، بافرهای ماندگار (`GrowBuffer`) و همگام‌سازی VSync (`PresentMode::Fifo`).
- **پشتیبانی عمیق از پروتکل‌های VT مدرن:** Kitty Graphics (`a=q/t/T/p/d` و chunked transfer)، Kitty Keyboard (`CSI > u`, `CSI < u`, `CSI = u`, `CSI ? u`)، Synchronized Output (`CSI ?2026`)، DECRQM، XTGETTCAP، XTVERSION، DECSLRM، SGR extended colors (هر دو حالت `:` و `;`)، underlineهای curly/dotted/dashed/double، OSC 4/7/8/10/11/12/52/104/110/111/112/133 و پاسخ‌های CSI 14t / 16t / 18t (پشتیبانی‌های هم‌سطح ترمینال‌های دسکتاپ مدرن مثل Kitty و Otty).
- **پچ اختصاصی seccomp خارجی اندروید در PRoot:** فایل `proot-android-seccomp.patch` که ترجمهٔ syscallهای قدیمی مسدودشده توسط فیلتر seccomp اندروید (`open`, `stat`, `access`, `poll`, `select`, `epoll_wait`, `utime`, `link`, `chmod`, `chown` و ...) و مخفی‌سازی فایل‌های داخلی `.l2s.*` در `getdents`/`getdents64` و `statx` را به‌صورت تمیز پیاده کرده است.
- **محیط واقعی Debian 13 (trixie) با تأیید یکپارچگی:** پین شدن SHA-256 برای ایمیج پایه، proot 5.4.0، talloc 2.4.3 و Starship 1.28.0 (که دقیقاً آخرین نسخهٔ منتشرشده در دسامبر ۲۰۲۶ است!)، به‌علاوهٔ استخراج امن zip با بررسی path traversal و symlink.
- **توجه جدی به امنیت و UX پایه:** محافظت در برابر Paste ناامن (وقتی bracketed paste خاموش است)، فیلتر کنترل‌کاراکترها در `normalize_paste` و `shell_quote_path`، اختیاری بودن OSC 52، ذخیرهٔ اتمی کانفیگ/سشن و حفظ کلیدهای ناشناخته در `to_json_merged`، انتخاب کلمه/خط با Double/Triple tap و Long-press همراه با دستگیره‌های کشیدنی و نوار شناور Copy/Select all، و بومی‌سازی کامل فارسی/انگلیسی با فونت Vazirmatn.
- **پشتیبانی از split pane و session restore و search با regex:** قابلیت‌هایی که در خود Termux به‌صورت بومی در سطح پنجره/UI وجود ندارند (در Termux باید به tmux یا screen متکی بود).

---

## ۴. بخش‌ها و قابلیت‌هایی که باید اضافه شوند (تحلیل شکاف در مقایسه با Termux و رقبا)

### الف) زیرساخت و پایداری سیستم‌عامل اندروید (اولویت بالا)

- **Foreground Service و نوتیفیکیشن دائمی:** مشابه Termux و قابلیت Keep awake در ترمینال Android 17، برای زنده نگه داشتن سشن‌ها هنگام خاموش شدن صفحه یا رفتن به پس‌زمینه (با دکمه‌های Exit و Acquire/Release WakeLock روی نوتیفیکیشن).
- **لایهٔ نازک Java/Kotlin (بدون Gradle، کامپایل با `javac` + `d8`):** بسیاری از قابلیت‌های حیاتی اندروید بدون یک Activity/Service/Receiver حداقلی ممکن نیستند: ForegroundService، FileProvider، DocumentsProvider، دریافت Intentهای اشتراک‌گذاری (`ACTION_SEND` / `RUN_COMMAND`)، `ConnectivityManager.registerDefaultNetworkCallback` و تشخیص تغییر حالت شب/روز (`onConfigurationChanged`).
- **پشتیبانی کامل از Storage Access Framework (DocumentsProvider):** در Termux کاربر می‌تواند از داخل فایل‌منیجرهای اندروید (یا اپ‌هایی مثل Acode) به مسیر خانهٔ لینوکس دسترسی مستقیم داشته باشد؛ در Darky به دلیل نداشتن DocumentsProvider، دسترسی دیگر اپ‌ها به `/root` داخل sandbox ممکن نیست.
- **مقابله با Phantom Process Killer و مدیریت باتری:** نمایش راهنمای درون‌برنامه‌ای در صورت قطع شدن غیرمنتظرهٔ فرایندها، دکمهٔ درخواست خروج از Battery Optimization (`ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`) و ثبت/نمایش دلیل خروج (`ApplicationExitInfo` در API 30+).
- **سازگاری کامل با صفحات حافظه ۱۶ KB:** هم‌راستاسازی `zipalign` و تمام `.so`ها (اجباری برای آپدیت در Google Play از ۱ فوریه ۲۰۲۷ و روی دستگاه‌های جدید Android 15+).

### ب) اکوسیستم API و ادغام با اندروید (الهام از Termux:API و پلاگین‌ها)

- **گسترش هِلپر `/usr/local/bin/darky` فراتر از ۶ دستور فعلی به مجموعه‌ای کاربردی‌تر:**
  - `darky-toast` و `darky-notification` (با پشتیبانی از `--id`، دکمه و حذف نوتیفیکیشن).
  - `darky-share` (ارسال فایل یا متن stdin با `Intent.ACTION_SEND` و FileProvider).
  - `darky-storage-get` (انتخاب فایل با system picker اندروید و تحویل در مهمان).
  - `darky-battery-status`، `darky-network-info`، `darky-dialog` و `darky-vibrate`.
  - `darky-media-scan` (برای دیده‌شدن فایل‌های تولیدشده در `/sdcard` داخل گالری/فایل‌منیجر).
  - `darky-reload-settings` (برای اعمال تغییرات فایل کانفیگ بدون انتظار برای polling).
- **دریافت دستور و اتوماسیون (RUN_COMMAND / ACTION_SEND / Widget / Boot):** یکپارچه‌سازی با Tasker، اجرای خودکار اسکریپت هنگام بوت (اختیاری شبیه Termux:Boot)، ویجت اجرای اسکریپت (شبیه Termux:Widget) و باز کردن فایل/لینک اشتراک‌گذاری‌شده از سایر اپ‌ها در ترمینال.

### پ) تجربهٔ کاربری موبایل و ورودی (Mobile UX)

- **نوار کلیدهای قابل سفارشی‌سازی و چندردیفه (extra-keys):** مانند `termux.properties` با پشتیبانی از `HOME`, `END`, `PGUP`, `PGDN`, `INS`, `DEL`, `F1-F12`, `/`, `-`, `|`, `~`, `\`, `{`, `}`, `:`، دکمهٔ Shift و تکرار کلید هنگام نگه‌داشتن (PGUP/PGDN/جهت‌ها).
- **نگاشت دکمه‌های صدا (Volume Keys):** Volume Down به‌عنوان Ctrl و Volume Up به‌عنوان modifier/کلیدهای ویژه (مانند Termux؛ VolDown+C/D/Z/L و VolUp+Q/E/T/W/S).
- **Pinch-to-Zoom دو انگشتی** برای تغییر زندهٔ اندازهٔ فونت و پشتیبانی از لمس چندگانه (مثلاً نگه داشتن کلید Ctrl روی نوار کلید هم‌زمان با تایپ روی کیبورد).
- **منو یا Drawer مدیریت تب‌ها و پنل‌ها:** چون در عرض موبایل بیش از ۳-۴ تب جا نمی‌شود، نیاز به اسکرول افقی نوار تب یا دکمهٔ لیست تب‌ها / کشیدن از لبه (مشابه Termux) به‌علاوهٔ دکمه‌های لمسی برای `split_right`/`split_down` و جابه‌جایی بین پنل‌ها است.
- **باز کردن لینک با لمس (Tap / Long-press) و اشتراک‌گذاری متن انتخاب‌شده:** در نوار شناور انتخاب، دکمهٔ Share کنار Copy و Select all (قابلیتی که Termux در `v0.119.0-beta` اضافه کرد) و دکمهٔ Open URL وقتی لینک لمس یا انتخاب می‌شود.
- **دکمه‌های لمسی در Search Bar و Palette:** دکمه‌های ↑ (قبلی)، ↓ (بعدی) و × (بستن) در نوار جستجو و دکمهٔ × در پالت دستورات.
- **انتخاب متن/URL بهتر و reflow خط‌ها** هنگام چرخش صفحه یا باز شدن کیبورد.
- **موتور فونت کامل‌تر:** افزودن `JetBrainsMono-BoldItalic.otf`، فونت آیکون (Symbols Nerd Font Mono سبک‌وزن برای نمایش صحیح گلیف‌های eza/nvim/lazygit/starship)، پشتیبانی از Emoji رنگی و fallback برای CJK (از طریق بارگذاری اختیاری از `/system/fonts` به‌عنوان fallback به‌جای افزایش شدید حجم APK).

### ت) محیط لینوکس، گرافیک و مدیریت توزیع

- **به‌کارگیری مجدد proot با seccomp داخلی یا حالت Hybrid/AVF اختیاری:**
  - بهینه‌سازی مسیر اجرای proot (حذف یا شرطی‌سازی `PROOT_NO_SECCOMP=1`، بررسی تفاوت‌های `termux/proot`).
  - در بلندمدت: ارائهٔ بکند اختیاری اتصال به Debian VM بومی اندروید (AVF) یا SSH برای دستگاه‌های Android 16/17 که `ro.virtualization.supported=true` دارند.
- **مدیریت فضای دیسک و Backup/Restore/Reset محیط Debian:** مشابه بخش Recovery در Android 16 Terminal، امکان پشتیبان‌گیری از `/root`، پاک کردن کش apt، بازنشانی rootfs به حالت اولیه و نمایش حجم مصرفی دیسک.
- **پشتیبانی از `darky` terminfo:** نصب فایل کامپایل‌شدهٔ `darky` در `/usr/share/terminfo/d/darky` به‌همراه تنظیم درست `TERM` یا حفظ سازگاری با `xterm-256color`.
- **قابلیت‌های بیشتر در Kitty Graphics و Sixel:** پشتیبانی از فشرده‌سازی `o=z` (zlib)، انتقال فایلی `t=f` / `t=t`، انیمیشن (`a=f`/`a=a`)، حذف دامنه‌ای (`d=x/y/z/r`) و به‌صورت بلندمدت پشتیبانی اختیاری از Sixel (بسیاری از ابزارهای CLI هنوز فقط Sixel دارند).
- **پشتیبانی از Termux:X11 / Wayland یا VNC (فاز آینده):** در صورت هدف‌گذاری روی ابزارهای گرافیکی لینوکس.

---

## ۵. فهرست کامل باگ‌های پیدا شده در بررسی کد

### 🔴 بحرانی (P0): از دست رفتن داده، کرش، امنیت انتشار

#### ۱. پاک شدن دائمی فایل‌های کاربر در `~/storage/` هنگام باز کردن اپ

- **محل:** `crates/darky-app/src/android.rs`، تابع `setup_android_storage_links()` (که در `prepare_environment()` در هر اجرا و در دستور `darky setup-storage` صدا زده می‌شود).
- **مشکل:** کد ابتدا `fs::remove_dir_all(&storage)` را روی کل دایرکتوری `~/storage` اجرا می‌کند. اگر کاربر فایل یا پوشهٔ واقعی (نه symlink) داخل `~/storage/` بگذارد، با ری‌استارت اپ یا اجرای `setup-storage` تمام آن داده‌ها بدون هشدار حذف می‌شوند.
- **راه‌حل:** فقط symlinkهای تعریف‌شده در آرایهٔ `links` را بررسی و بازسازی کنید (`symlink_metadata().is_symlink()`) و اگر مسیر واقعی/فایل غیرsymlink وجود دارد، دست نخورده باقی بماند و هشدار لاگ شود.

#### ۲. عدم پیاده‌سازی `suspended()` و نشت/کرش سطح GPU هنگام بازگشت از پس‌زمینه

- **محل:** `crates/darky-app/src/lib.rs`، `impl ApplicationHandler for App` (`can_create_surfaces()`).
- **مشکل:** متد `suspended()` پیاده‌سازی نشده است. وقتی اندروید `ANativeWindow` را هنگام رفتن به پس‌زمینه یا چرخش از بین می‌برد و دوباره `can_create_surfaces()` را صدا می‌زند، کد مجدداً `Window`، `wgpu::Instance`، `Surface`، `Device`، `Queue` و `Renderer` می‌سازد بدون اینکه قبلی‌ها را پاک کرده باشد (ریسک `EGL_BAD_NATIVE_WINDOW` / "already connected" و مصرف VRAM). همچنین در پایان `android_main()`، `WAKE_LOCK` آزاد نمی‌شود، تردهای `darky-helper-server` و `darky-guest-network` متوقف نمی‌شوند و اجرای مجدد `android_main()` باعث `std::process::exit(0)` و کشته شدن تمام شل‌های فعال می‌شود.
- **راه‌حل:** پیاده‌سازی کامل `suspended()` برای drop کردن ایمن `gpu.surface` (و آزادسازی منابع وابسته)، افزودن پرچم توقف (`AtomicBool`) برای تردهای پس‌زمینه و آزادسازی `WAKE_LOCK` هنگام خروج از حلقهٔ رویداد.

#### ۳. خروج ناگهانی اپ با بستن آخرین تب و پاک شدن سشن

- **محل:** `crates/darky-app/src/lib.rs`، `HitAction::CloseTab`, `close_tab()`, `handle_shortcut("close_tab")`.
- **مشکل:** پس از بسته شدن آخرین تب (`self.tabs.is_empty()`), کد `event_loop.exit()` را روی اندروید هم صدا می‌زند و علاوه بر این `save_session()` فایل `session.json` را حذف می‌کند. در اندروید به دلیل محدودیت تک‌`EventLoop` در winit، این کار عملاً اپ را می‌کشد و در اجرای بعدی کل فرایند restart می‌شود.
- **راه‌حل:** روی اندروید هنگام بستن آخرین تب، یا یک تب جدید باز شود یا `move_task_to_back()` اجرا گردد (بدون `event_loop.exit()`).

#### ۴. Fallback بی‌صدا به کلید Debug در بیلد Release CI

- **محل:** `scripts/build-android.sh` و `.github/workflows/android-release.yml`.
- **مشکل:** اگر سکرت `DARKY_ANDROID_KEYSTORE_BASE64` در GitHub Actions تعریف نشده باشد یا نام آن اشتباه باشد، اسکریپت حتی با فلگ `--release` بدون هیچ خطایی APK را با `debug.keystore` امضا و منتشر می‌کند. این موضوع هم ریسک امنیتی دارد و هم باعث می‌شود کاربران بعدی نتوانند آپدیت امضاشده با کلید اصلی را نصب کنند.
- **راه‌حل:** در حالت `--release` روی تگ (`refs/tags/v*`)، نبود `DARKY_ANDROID_KEYSTORE` باید با خطا (`exit 1`) بیلد را متوقف کند؛ fallback به کلید debug فقط با فلگ صریح مثل `--allow-debug-sign` مجاز باشد.

### 🟠 بالا (P1): کارایی، سازگاری اندروید ۱۵/۱۶، پروتکل‌ها، مصرف باتری

#### ۱. غیرفعال شدن بی‌دلیل شتاب seccomp داخلی PRoot

- **محل:** `crates/darky-app/src/android.rs`، تابع `write_launch_wrapper()`.
- **مشکل:** این تابع به‌طور دائم `export PROOT_NO_SECCOMP=1` می‌نویسد. گرچه پچ `proot-android-seccomp.patch` مربوط به فیلتر seccomp خارجی اندروید (`SYS_SECCOMP`/`SIGSYS`) است، فعال بودن `PROOT_NO_SECCOMP=1` فیلتر seccomp داخلی خود PRoot را خاموش می‌کند و باعث می‌شود هر syscall با سربار کامل ptrace متوقف شود (کاهش شدید سرعت اجرای apt، git، npm، کامپایلرها و اسکریپت‌ها).
- **راه‌حل:** بررسی و تست دقیق روی دستگاه‌های واقعی (Android 10 تا 16/17، arm64 و x86_64) و فقط در صورت نیاز روی کرنل‌های معیوب به‌صورت شرطی یا با گزینهٔ کاربر در تنظیمات فعال کردن `PROOT_NO_SECCOMP=1`.

#### ۲. عدم هم‌راستاسازی ۱۶ KB در `zipalign` و کتابخانه‌های بومی

- **محل:** `scripts/build-android.sh` و `scripts/build-android-runtime.sh`.
- **مشکل:** `zipalign -f -p 4` تراز ۴ KB تولید می‌کند، نه ۱۶ KB. همچنین پرچم `-Wl,-z,max-page-size=16384` فقط برای `libandroid-shmem.so` ست شده است و برای `libtalloc.so.2`، proot، loader و `libdarky_app.so` روی NDKهای قدیمی‌تر از r28 تضمینی برای تراز ۱۶ KB وجود ندارد (در CI از NDK 28.2.13676358 استفاده می‌شود که به‌صورت پیش‌فرض ۱۶ KB را اعمال می‌کند).
- **راه‌حل:** استفاده از `zipalign -f -P 16 4` (نیازمند build-tools 35.0.0-rc3+ که در CI نصب است)، افزودن `-Wl,-z,max-page-size=16384 -Wl,-z,common-page-size=16384` به LDFLAGS همهٔ باینری‌ها و افزودن مرحلهٔ بررسی خودکار تراز ELF با `llvm-readelf` یا اسکریپت `check_elf_alignment.sh` در CI.

#### ۳. `libandroid-shmem.so` عملاً بلااستفاده است و اشکالات داخلی دارد

- **محل:** `packaging/android-runtime/libandroid-shmem/shmem.c` و `scripts/build-android-runtime.sh` و `crates/darky-core/src/pty.rs`.
- **مشکل:** این کتابخانه با bionic (`-llog`) کامپایل و در `runtime.zip` قرار می‌گیرد، اما نه proot به آن لینک می‌شود و نه جایی `LD_PRELOAD` می‌شود (باینری‌های Debian با glibc نیز نمی‌توانند یک `.so` کامپایل‌شده با bionic را بارگذاری کنند). داخل خود `shmem.c` نیز:
  - به `/dev/ashmem` تکیه می‌کند (در حالی که در نسخهٔ جدید `termux/libandroid-shmem` استفاده از `ASharedMemory` برای API 26+ اضافه شده و برای نسخه‌های جدیدتر `memfd_create` مطرح است).
  - در `shmget()` شرط خطای سوکت به‌اشتباه `if (!sock)` است (خروجی خطای `socket()` مقدار `-1` است نه `0`).
  - از `sprintf` بدون کنترل طول بافر استفاده شده و در `ancil_recv_fd()` فیلدهای `cmsg_level`/`cmsg_type`/`msg_controllen` بررسی نمی‌شوند.
  - حلقهٔ `while (true)` در `shmget()` هنگام خطای دائمی `symlink()` می‌تواند بی‌نهایت بچرخد.
- **راه‌حل:** اگر نیازی به آن در بخش host نیست، از `runtime.zip` حذف شود تا حجم APK کمتر شود؛ در این صورت به آخرین `termux/libandroid-shmem` با `ASharedMemory`/`memfd_create` ارتقا یابد. همچنین متغیر بی‌استفادهٔ `PROOT_LOADER32` در `pty.rs` حذف شود چون loader32 ساخته نمی‌شود.

#### ۴. مصرف بی‌مورد باتری توسط تردهای polling و تایمرها در پس‌زمینه

- **محل:** `crates/darky-app/src/android.rs` (`start_guest_network_watcher()`) و `crates/darky-app/src/lib.rs` (`about_to_wait()`).
- **مشکل:** `start_guest_network_watcher` هر ۵ ثانیه یک‌بار حتی در پس‌زمینه بیدار می‌شود و JNI `ConnectivityManager` را صدا می‌زند. همچنین `about_to_wait()` روی اندروید هر ۴۵۰ میلی‌ثانیه (`poll_cwds` با اینکه `use_proc_cwd=false` است و OSC 7 در `process_tab_effects()` گرفته می‌شود!)، هر ۵۰۰ میلی‌ثانیه (`poll_config`) و هر ۵۳۰ میلی‌ثانیه (`cursor_blink`) حلقه را بیدار می‌کند.
- **راه‌حل:** متوقف کردن polling در حالت suspended / پس‌زمینه، حذف تایمر ۴۵۰ms برای `poll_cwds` روی اندروید و جایگزینی polling DNS با `ConnectivityManager.registerDefaultNetworkCallback` (در کنار کپی کردن `getDomains()` برای search domains).

#### ۵. احتمال قفل شدن خوانندهٔ PTY در صف مشترک `pty_events` و افت بایت در `write_bytes`

- **محل:** `crates/darky-app/src/lib.rs` (`add_tab_at()`) و `crates/darky-core/src/pty.rs` (`write_bytes()`).
- **مشکل:** یک صف مشترک (`len > 256`) بین همهٔ تب‌ها وجود دارد و `proxy.wake_up()` بعد از حلقهٔ `while ... sleep(2ms)` صدا زده می‌شود! اگر یک تب خروجی سنگین تولید کند، همهٔ تب‌های دیگر هم بلاک می‌شوند و اگر wake-up قبلی از دست رفته باشد، ترد خواننده می‌تواند معطل بماند. در `write_bytes()` هم `sync_channel(1024)` با `try_send()` در صورت حجم بالای Paste یا پاسخ‌های VT خطا/افت بایت می‌دهد.
- **راه‌حل:** صدا زدن `proxy.wake_up()` قبل از حلقهٔ انتظار (و ترجیحاً صف/کانال جداگانه برای هر تب یا پرچم اتمی wakeup-coalescing).

#### ۶. سقف حافظهٔ بسیار بالای Kitty Graphics (خطر OOM / LMK روی گوشی)

- **محل:** `crates/darky-term/src/kitty_graphics.rs`.
- **مشکل:** ثابت‌های `MAX_IMAGE_BYTES = 128 MB`، `MAX_TOTAL_BYTES = 320 MB` و `MAX_PAYLOAD_B64 = 180 MB` برای دسکتاپ مناسبند اما روی گوشی‌های اندروید (یا لپ‌تاپ/امولیتور ۸ GB RAM) می‌توانند مصرف پیک را به ۴۰۰-۶۰۰ MB برسانند و باعث کشته شدن اپ توسط Android LMK شوند.
- **راه‌حل:** تعریف سقف پایین‌تر با `cfg(target_os = "android")` (مثلاً ۱۶-۳۲ MB برای هر تصویر، ۶۴-۹۶ MB مجموع و ۳۲-۴۸ MB برای payload در حال انتقال).

#### ۷. خراب شدن مجوزهای فایل‌های Debian در `extract_zip()`

- **محل:** `crates/darky-app/src/android.rs`، تابع `extract_zip()` و `encode_mode()`.
- **مشکل:** تمام دایرکتوری‌ها و فایل‌های اجرایی به `0o700` و همهٔ فایل‌های غیر اجرایی به `0o600` تبدیل می‌شوند. فقط `/tmp` (`0o1777`) و `/usr/local/bin/darky` (`0o755`) بازنویسی می‌شوند. سرویس‌ها و ابزارهایی که کاربر را تغییر می‌دهند (`nobody`, `www-data`, `_apt`, `sshd`, `postgres`) یا پرمیشن `/usr`, `/etc`, `/lib`, `/var/tmp` را بررسی می‌کنند ممکن است با خطا مواجه شوند.
- **راه‌حل:** حفظ بیت‌های خواندن/اجرای گروه و دیگران (با حذف setuid/setgid و جلوگیری از world-writable بیرون از `/tmp` و `/var/tmp`، یعنی حفظ `0o755`/`0o644` و تنظیم `0o1777` روی `/var/tmp`).

#### ۸. عدم کارکرد حالت «همگام با سیستم» (`mode: "system"`) روی اندروید

- **محل:** `crates/darky-app/src/appearance.rs` و `assets/presets.json`.
- **مشکل:** پیش‌فرض `presets.json` مقدار `"mode": "system"` است، اما `detect_system_light()` روی اندروید همیشه `None` برمی‌گرداند و عملاً اپ همیشه تیره می‌ماند.
- **راه‌حل:** خواندن `getResources().getConfiguration().uiMode & UI_MODE_NIGHT_MASK` از طریق JNI هنگام شروع و Resume (و در صورت افزودن لایهٔ Java/Kotlin، گوش دادن به `onConfigurationChanged`).

#### ۹. نبود reflow متن هنگام `resize()` (چرخش صفحه / باز شدن کیبورد / Split)

- **محل:** `crates/darky-term/src/terminal.rs` (`resize()`) و `crates/darky-term/src/grid.rs` (`Line::resize()`).
- **مشکل:** با کاهش عرض ترمینال (مثلاً چرخاندن گوشی از افقی به عمودی یا Split کردن پنل)، خطوط با truncate بریده می‌شوند و خطوط wrapped بازیابی/Reflow نمی‌شوند.
- **راه‌حل:** پیاده‌سازی logical-line reflow برای خطوط wrapped در primary screen و به‌روزرسانی دقیق موقعیت cursor و selection.

#### ۱۰. بروز `FileUriExposedException` هنگام باز کردن لینک‌های `file://` روی اندروید ۷+

- **محل:** `crates/darky-app/src/lib.rs` (`open_url()`) و `crates/darky-app/src/android.rs` (`open_url()`).
- **مشکل:** `lib.rs` طرح `file://` را مجاز می‌داند و بدون عبور از `url_allowed()` آن را مستقیم به `Intent.ACTION_VIEW` می‌دهد. بدون FileProvider و تبدیل به `content://`، اندروید ۷+ خطای `FileUriExposedException` می‌دهد. همچنین `android::open_url()` به‌صورت ناهم‌زمان روی ترد Java اجرا می‌شود و هِلپر همیشه کد خروج `0` برمی‌گرداند حتی اگر `ActivityNotFoundException` رخ دهد.
- **راه‌حل:** راه‌اندازی FileProvider (یا حذف/رد واضح `file://` در `open_url` اندروید تا زمان افزودن آن) و انتظار کوتاه/کانال همگام برای بازگرداندن کد خطای واقعی به هِلپر `darky-open-url`.

#### ۱۱. مصرف RAM بالا در مرحلهٔ بسته‌بندی APK

- **محل:** `scripts/build-android.sh` (اسکریپت پایتون درج `rootfs.zip` و `runtime.zip`).
- **مشکل:** `.read_bytes()` کل آرشیوهای بزرگ را یک‌جا در RAM می‌خواند.
- **راه‌حل:** جایگزینی با `zf.write(asset, arcname, compress_type=zipfile.ZIP_STORED)` برای استریم مستقیم از دیسک.

### 🟡 متوسط (P2): باگ‌های پروتکل، ورودی، UI/UX موبایل، BiDi، IPC

#### ۱. پروتکل پاسخ هِلپر روی بایت `\0` می‌شکند + نبود سقف تعداد ترد

- **محل:** `crates/darky-app/src/android.rs` (`handle_helper_client()`) و `packaging/android-helper/darky.c`.
- **مشکل:** اگر متن کلیپ‌بورد شامل `\0` باشد، `memchr` در `darky.c` خروجی stdout را قطع کرده و باقی را به stderr می‌ریزد. همچنین به ازای هر اتصال روی `am.sock` یک ترد OS بدون هیچ سقفی ساخته می‌شود. در `url_allowed()` نیز مقایسهٔ scheme به حروف بزرگ/کوچک حساس است (`HTTPS://` رد می‌شود) و در `parse_shell_words()` تبدیل `\xNN` با `u8 as char` بایت‌های `>= 0x80` را خراب می‌کند.
- **راه‌حل:** استفاده از قاب‌بندی length-prefixed (مثلاً ۴ بایت `u32` big-endian برای طول stdout و stderr)، افزودن محدودیت هم‌زمانی (semaphore/thread pool کوچک)، استفاده از `to_ascii_lowercase()` در `url_allowed()` و بایت‌محور کردن `\xNN`.

#### ۲. از دست رفتن LANG و نبود TZ در مهمان Debian + نقص OSC 7

- **محل:** `crates/darky-core/src/pty.rs` (`android_guest_env()`), `crates/darky-app/src/android.rs` (`OSC7_*`, `DPKG_HOOK_SH`), `scripts/android-rootfs.py` و `crates/darky-term/src/terminal.rs`.
- **مشکل:** `android_guest_env()` مقدار `LANG=C.UTF-8` را هاردکد کرده و لوکال اندروید (`android_locale()`) را که در `android.rs` خوانده شده نادیده می‌گیرد؛ همچنین `TZ` از `java.util.TimeZone.getDefault().getID()` به مهمان پاس داده نمی‌شود (ساعت داخل Debian روی UTC می‌ماند). هوک‌های OSC 7 نیز مسیر `$PWD` را بدون hostname و بدون percent-encoding (مطابق RFC 8089) چاپ می‌کنند؛ نام پوشه‌های دارای فاصله یا `#/?/%` می‌تواند مشکل‌ساز شود. در سمت دریافت (`terminal.rs`) نیز مقدار `file://darky` بدون `/` باعث ذخیرهٔ `"darky"` به عنوان مسیر می‌شود.
- **راه‌حل:** پاس دادن `TZ` (و در صورت تمایل `LC_TIME`/`LANG` در صورت تولید locale مربوطه)، percent-encode کردن `$PWD` در هوک‌های OSC 7 (و افزودن hostname) و حذف `?query`/`#fragment` و رد مسیرهای نسبی در `terminal.rs`.

#### ۳. مشکل Ctrl با ارقام و `/` در `handle_ime_commit()` و نبود Kitty encoding

- **محل:** `crates/darky-app/src/lib.rs`، تابع `handle_ime_commit()`.
- **مشکل:** برخلاف `terminal.rs::ctrl_byte()`، وقتی کیبورد مجازی متن را به‌صورت IME commit ارسال می‌کند، ترکیب Ctrl با `2..8` و `/` (مهم‌ترین ترکیب: `Ctrl+/` یعنی `0x1f` برای undo در Vim/Emacs/Bash) کار نمی‌کند و پروتکل Kitty keyboard نیز در حالت latch رعایت نمی‌شود.
- **راه‌حل:** مسیردهی `handle_ime_commit()` در حالت `mobile_ctrl`/`mobile_alt` از طریق `terminal.encode_key()` / `ctrl_byte()`.

#### ۴. تک‌ردیف بودن و تنگی شدید نوار کلید (`draw_keybar`)

- **محل:** `crates/darky-app/src/ui.rs`، تابع `draw_keybar()`.
- **مشکل:** ۱۱ دکمه در یک ردیف فشرده شده‌اند (در صفحهٔ ۳۶۰dp هر دکمه فقط حدود ~۲۹dp عرض دارد؛ بسیار کوچک‌تر از استاندارد ۴۸dp اندروید) و برچسب‌های Copy/Paste/بچسبان/Ctrl به دلیل `clip: None` می‌توانند روی هم بیفتند یا از قاب خارج شوند.
- **راه‌حل:** نوار کلید ۲ ردیفه یا قابل اسکرول افقی + قابلیت شخصی‌سازی کلیدها و تنظیم `clip` روی هر دکمه.

#### ۵. پنهان شدن تب‌های اضافی، کوچک بودن دکمهٔ بستن تب و نبود دکمه‌های لمسی در Search/Palette

- **محل:** `crates/darky-app/src/ui.rs` (`draw_tabs()`, `draw_search_bar()`, `draw_palette()`).
- **مشکل:** در `draw_tabs()` اگر مجموع عرض تب‌ها از فضا بیشتر شود، با `break;` بقیهٔ تب‌ها به‌طور کامل ناپدید می‌شوند و هیچ اسکرول یا فهرست تب‌هایی وجود ندارد؛ عرض دکمهٔ بستن تب (`17.0 * s`) برای لمس کوچک است. در `draw_search_bar()` دکمه‌های لمسی قبلی/بعدی/بستن وجود ندارد و کاربر بدون کیبورد سخت‌افزاری نمی‌تواند بین نتایج جستجو حرکت کند.
- **راه‌حل:** افزودن لیست کشویی/اسکرول تب‌ها، بزرگ‌تر کردن hit-box بستن تب، و افزودن دکمه‌های ↑/↓/× در Search Bar و × در Palette.

#### ۶. خراب شدن ترتیب کلمات در جملات فارسی چندکلمه‌ای (`RunKind::Rtl`)

- **محل:** `crates/darky-app/src/ui.rs`، `draw_terminal()`.
- **مشکل:** کاراکتر فاصله `' '` به‌عنوان `RunKind::Ascii` طبقه‌بندی می‌شود، پس یک جملهٔ فارسی مثل «سلام دنیا» به چند run جدا شکسته شده و کلمات به‌ترتیب چپ‌به‌راست کنار هم قرار می‌گیرند.
- **راه‌حل:** پیاده‌سازی یک pass سبک BiDi در سطح سطر (مثلاً بر پایهٔ `unicode-bidi`) برای یکپارچه‌سازی فاصله‌ها و علائم نگارشی مجاور حروف RTL (با حفظ جایگاه دقیق در گرید یا حالت رندر مبتنی بر پاراگراف برای خطوط RTL).

#### ۷. نمایش گزینه‌های بی‌اثر و متن‌های دسکتاپ روی اندروید

- **محل:** `crates/darky-app/src/ui.rs`، `crates/darky-app/src/lib.rs`، `crates/darky-render/src/renderer.rs` و `crates/darky-app/src/i18n.rs`.
- **مشکل:**
  - گزینهٔ Surface (Glass/Matte/Solid) و اسلایدر Opacity در تنظیمات اندروید نمایش داده می‌شوند اما در `renderer.rs` مقدار `effective_opacity` استفاده نمی‌شود و در اندروید پنجرهٔ پشتی/کامپوزیتور شفاف وجود ندارد (در صورت انتخاب `PreMultiplied` در `configure_surface` فقط پشت ترمینال را نیمه‌شفاف روی `#0B0F17` می‌کند!).
  - `layout.corner_radius` روی اندروید `12.0 * scale` می‌شود (چون `is_maximized()` مقدار `false` برمی‌گرداند) و یک کادر گرد دسکتاپ دور صفحهٔ تمام‌صفحهٔ گوشی می‌کشد.
  - رشته‌های `i18n.rs` روی اندروید میانبرهای دسکتاپ (`Ctrl+Shift+T`, `Ctrl+,`)، عبارت «میزکار» و «دسترسی مدیر» (در مودال نصب شل) را نشان می‌دهند.
- **راه‌حل:** پنهان کردن Surface/Opacity (یا پیاده‌سازی عکس پس‌زمینه/شفافیت واقعی با Wallpaper در آینده)، صفر کردن `corner_radius` روی اندروید و انتخاب `CompositeAlphaMode::Opaque`، و افزودن رشته‌های مخصوص موبایل در `i18n.rs`.

#### ۸. موارد جزئی‌تر در `terminal.rs`، `kitty_graphics.rs`، `parser.rs`، `pty.rs` و `integrations`

- **`terminal.rs`:**
  - در `erase_display(2)` بررسی `alt_active` اضافه شود تا پاک کردن alt screen تصاویر primary را حذف نکند.
  - پس از ED 3 (`\x1b[3J`) از سمت PTY، `tab.selection` در `lib.rs` نیز پاک یا rebase شود.
  - در DECSCNM (mode 5) رنگ‌های override‌شده با OSC 10/11 حفظ شوند.
  - در `enter_alt_screen()` وضعیت `slrm_enabled`/margins مدیریت شود.
  - در `mode_state()` (DECRQM) پاسخ برای مدهای `5, 1005, 1015, 2027, 8452` کامل شود.
  - در `print_char()` با DECSLRM و عرض ۱ سلول، نوشتن کاراکتر دو‌سلولی از حاشیه راست بیرون نزند.
- **`kitty_graphics.rs`:** حذف `\r`/`\n` قبل از `STANDARD.decode` برای base64های چندخطی.
- **`parser.rs`:** وقتی تعداد بایت پارامتر از `MAX_CSI_PARAMS` گذشت، به‌جای برش خاموش، انتقال به `CsiIgnore` انجام شود.
- **`pty.rs`:** پشتیبانی از مسیرهای `/storage`, `/mnt`, `/system`, `/apex`, `/vendor`, `/product`, `/system_ext`, `/odm` در `guest_to_host()`.
- **`lib.rs`:**
  - ذخیرهٔ سشن هنگام تغییر OSC 7 cwd (با debounce) تا با کشته شدن اپ توسط LMK آخرین پوشه حفظ شود.
  - ریست کردن `set_android_guest_shell(None)` داخل `HitAction::Reset`.
  - پاک کردن selection فعال با دکمهٔ Back قبل از بستن کیبورد.
  - مقیاس‌دهی آستانهٔ `sync_keyboard_state` به `64.0 * scale` (به‌جای پیکسل خام).
  - جستجوی متقاطع روی خطوط soft-wrap‌شده.
  - عدم استفاده از `unwrap()` روی `ImeEnableRequest::new(...)`.
- **`integrations.rs`:**
  - بازنشانی یا تلاش مجدد `apt-get update` در صورت stale بودن لیست‌ها (`APT_LISTS_UPDATED` اکنون برای کل عمر پروسه `true` می‌ماند).
  - دقیق‌تر کردن بررسی PATH در `ensure_starship_init()` به‌جای جستجوی سادهٔ زیررشته `.local/bin`.
  - نوشتن اتمی `/etc/zsh/zshrc` در `ensure_guest_zsh_osc7()`.

### 🟢 پایین (P3): بهینه‌سازی، تمیزکاری و همگامی مستندات

- **دو pass رندر تمام‌صفحه حتی در حالت opaque (`renderer.rs`):** وقتی `transparent == false` و `corner_radius == 0`، رندر در تکسچر offscreen `Rgba8UnormSrgb` و سپس composite روی swapchain پهنای‌باند GPU موبایل (TBDR مثل Adreno/Mali) را دو برابر می‌کند. همچنین در `configure_surface()` قبل از ایندکس `[0]` روی `caps.formats` و `caps.present_modes` باید حالت خالی مدیریت شود.
- **کش `ShapedKey` (`renderer.rs`):** در هر فریم برای همهٔ سطرها رشته‌ها کلون و هش می‌شوند؛ کش کردن کلید بر پایهٔ generation/dirty row در Terminal مصرف CPU را به‌طور محسوسی کاهش می‌دهد.
- **پایداری `VERSION_CODE` (`scripts/build-android.sh`):** الگوی `IFS=.` در صورت وجود پسوند پیش‌انتشار (مثل `0.4.0-beta.1`) شکست می‌خورد.
- **عرض نشانگر Underline روی کاراکترهای دوسطری (`ui.rs`):** استفاده از `cursor_w` به‌جای `cell_w`.
- **مغایرت مستندات با کد:** `DESIGN.md` از `Limits::downlevel_defaults()` نام می‌برد در حالی که `lib.rs` از `Limits::downlevel_webgl2_defaults()` استفاده می‌کند؛ در `README.md` به `vendor/glyphon/` اشاره شده که در فهرست فایل‌های آپلودشده حضور ندارد (بررسی شود که commit شده یا submodule است).
- **وابستگی beta:** `winit = "=0.31.0-beta.5"` به یک نسخهٔ بتا پین شده؛ برای ثبات بلندمدت باید مسیر ارتقا به نسخهٔ پایدار 0.31 زیر نظر باشد.
- **عدم وجود تست‌های یکپارچگی اندروید در CI:** `android-release.yml` فقط APK می‌سازد؛ هیچ `cargo test --workspace`، clippy یا بررسی تراز ELF/۱۶KB در workflow وجود ندارد.

---

## ۶. نقشه راه و چک‌لیست کارهای اجرایی

> **به‌روزرسانی چک‌لیست — ۲۵ دسامبر ۲۰۲۶:** هر مورد بر اساس کد فعلی بررسی شد. `[x]` یعنی انجام‌شده و `[ ]` یعنی باقی‌مانده؛ موارد نیمه‌کاره با «جزئی» مشخص شده‌اند و تیک نمی‌خورند.

### فاز ۱: پایداری، امنیت و رفع باگ‌های بحرانی (فوری، v0.4.1)

- [x] اصلاح `setup_android_storage_links()` در `android.rs` تا فایل‌های واقعی داخل `~/storage/` پاک نشوند. — symlinkهای استاندارد به‌روزرسانی می‌شوند و فایل/دایرکتوری/لینک سفارشی کاربر دست‌نخورده می‌ماند.
- [x] پیاده‌سازی `ApplicationHandler::suspended()` در `lib.rs` و مدیریت آزادسازی تردها و `WAKE_LOCK` در `android_main()`. — `suspended`/`resumed`/`destroy_surfaces`/`can_create_surfaces`/`about_to_wait` پیاده شده‌اند؛ خروج از پس‌زمینه polling را متوقف می‌کند، IME/touch را لغو و session را ذخیره می‌کند، و خروج `android_main` helper server/guest setup/wake lock/session service را می‌بندد.
- [x] تغییر رفتار بستن آخرین تب روی اندروید (جلوگیری از `event_loop.exit()` و پاک شدن `session.json`). — روی اندروید `after_tab_closed()` به‌جای خروج یک تب تازه باز می‌کند و session را ذخیره می‌کند؛ رفتار خروج دسکتاپ حفظ شده است.
- [x] حذف fallback به `debug.keystore` در بیلد `--release` روی تگ‌ها در `build-android.sh` و `android-release.yml`. — بیلد `--release` بدون keystore خطا می‌دهد مگر با `--allow-debug-sign`؛ workflow تگ‌های بدون secret را رد می‌کند و `allow_debug_sign` را روی تگ‌ها نمی‌پذیرد.
- [x] سقف‌گذاری `count` در `terminal.rs::scroll_up()` و اصلاح `scroll_offset`/selection پس از ED 3. — `count` با `bottom - top + 1` سقف‌گذاری شده و ED 3 `scroll_offset`، نشانگرهای OSC 133، placementها و selection فعال را بازپایه‌گذاری می‌کند.
- [x] اصلاح ترتیب `proxy.wake_up()` قبل از sleep در `add_tab_at()` و بررسی صف مجزا برای هر تب. — `PtyQueue` مجزا برای هر تب در `App.pty_queues` ثبت می‌شود، `proxy.wake_up()` پیش از back-pressure/sleep صدا زده می‌شود و `drain_pty_events` بر اساس tab id کار می‌کند.
- [x] اصلاح `zipalign -f -P 16 4`، افزودن پرچم تراز ۱۶ KB به همهٔ باینری‌های بومی و چک خودکار ELF در CI. — `-P 16 4`، `max-page-size=16384` و بررسی `PT_LOAD >= 16384` با `llvm-readelf` در `build-android.sh` (که CI اجرا می‌کند).
- [x] جایگزینی `.read_bytes()` با `zf.write()` در مرحلهٔ پکیج APK (`build-android.sh`). — نوشتن streaming با `zf.write(...)` و `ZIP_STORED` انجام می‌شود.
- [x] اصلاح باگ‌های کوچک سریع: `HitAction::Reset` (پاک کردن symlink شل)، `64.0 * scale` در `sync_keyboard_state()`، Back برای پاک کردن selection قبل از بستن کیبورد، `corner_radius = 0.0` و `Opaque` روی اندروید، و `cursor_w` برای نشانگر زیرخطی. — همه پیاده شده‌اند: Reset شل را پاک می‌کند، آستانه `64.0 * scale` است، Back ابتدا selection را پاک می‌کند، `corner_radius = 0.0`/`Opaque` تنظیم می‌شود و نشانگر زیرخطی از `cursor_w` استفاده می‌کند.

### فاز ۲: کارایی، کیفیت رندر و سازگاری محیط Debian (v0.5.0)

- [x] تست و فعال‌سازی مجدد seccomp داخلی PRoot (حذف یا شرطی‌سازی `PROOT_NO_SECCOMP=1`). — `PROOT_NO_SECCOMP=1` دیگر دائمی ست نمی‌شود؛ فقط بعد از شکست probe یک‌باره فعال می‌شود و `android-rootfs.py` هم آن را ست نمی‌کند.
- [x] تصمیم‌گیری دربارهٔ `libandroid-shmem.so`: حذف کامل از `runtime.zip` اگر بلااستفاده است، یا ارتقا به `ASharedMemory`/`memfd_create` و حذف `PROOT_LOADER32`. — `libandroid-shmem` حذف شد و `PROOT_LOADER32` دیگر ست/استفاده نمی‌شود.
- [x] حفظ پرمیشن‌های صحیح (`0o755`/`0o644` و `0o1777` روی `/var/tmp`) هنگام استخراج rootfs. — `encode_mode`/`sanitize_file_mode` اجرایی‌ها را `0o755`، فایل‌های معمولی را `0o644` و `/var/tmp` و `/tmp` را `0o1777` می‌کنند.
- [x] انتقال `TZ` و لوکال مناسب به محیط مهمان Debian در `pty.rs` و RFC 8089 percent-encoding در هوک‌های OSC 7 و پارسر `terminal.rs`. — `TZ` و locale در محیط مهمان منتقل می‌شوند، `LANG` از locale اندروید نوشته می‌شود و هوک‌های OSC 7 مسیر را percent-encode می‌کنند (با `percent_decode` در پارسر).
- [x] کاهش سقف حافظهٔ `kitty_graphics.rs` روی اندروید و پشتیبانی از base64 دارای newline. — سقف‌های اندروید ۲۴ MiB هر تصویر، ۸۰ MiB مجموع و ۴۰ MiB payload است و `decode_base64_ws` base64 چندخطی را می‌پذیرد.
- [x] پیاده‌سازی line reflow هنگام `resize()` (به‌خصوص برای چرخش صفحه و باز شدن کیبورد). — `Terminal::resize()` از `reflow_primary` استفاده می‌کند.
- [x] پیاده‌سازی تشخیص واقعی Light/Dark سیستم اندروید (`uiMode`) در `appearance.rs`. — `system_prefers_light()` از `Configuration.uiMode` می‌خواند (با polling دوره‌ای).
- [x] بهینه‌سازی مصرف باتری: حذف تایمر ۴۵۰ms `poll_cwds` روی اندروید، توقف polling در پس‌زمینه، و جایگزینی polling ۵ ثانیه‌ای DNS با callback. — تایمرهای `next_cwd_poll`/`next_config_poll` روی اندروید کامپایل نمی‌شوند، `suspended_background` polling را متوقف می‌کند و `ConnectivityManager.registerDefaultNetworkCallback` + `uiMode` callback جای polling را گرفته‌اند.
- [x] بهبود پروتکل سوکت `am.sock` به قاب‌بندی length-prefixed، محدودیت هم‌زمانی کلاینت‌ها، `ctrl_byte` کامل در `handle_ime_commit()` و رفع case-sensitivity در `url_allowed()`. — فریمینگ `DKY1` با سازگاری legacy، سقف فریم/صف و ۸ worker، و `ctrl_byte` با ارقام و `/` پیاده شده است.
- [ ] بهبود `renderer.rs`: مسیر مستقیم بدون pass اضافهٔ offscreen در حالت opaque، افزودن `JetBrainsMono-BoldItalic`، fallback سبک برای Nerd Font/Emoji/CJK (یا استفاده از `/system/fonts`) و بررسی/رفع نمایش جملات فارسی چندکلمه‌ای (BiDi). — **جزئی:** مسیر opaque مستقیم به swapchain، fallback فونت‌های سیستم و BiDi انجام شده‌اند؛ فقط `JetBrainsMono-BoldItalic.otf` در assets نیست و بهینه‌سازی cache کلید `ShapedKey` انجام نشده است.

### فاز ۳: قابلیت‌های کلیدی موبایل هم‌تراز با Termux (v0.6.0)

- [ ] افزودن یک لایهٔ نازک Java/Kotlin (بدون Gradle، کامپایل با `javac` + `d8` در همان `build-android.sh`) برای:
  - [x] ForegroundService + نوتیفیکیشن پایدار با اکشن‌های Wake Lock و Exit. — `DarkyService` و `DarkyNotifications` پیاده شده‌اند.
  - [x] FileProvider/`darky-share` برای پشتیبانی امن از اشتراک‌گذاری و دستور `darky-share`. — `darky-share` فایل مهمان را به `cacheDir/shared/` با نام امن کپی و با `Intent.ACTION_SEND` از طریق content URI با authority `dev.darky.darky.fileprovider` به اشتراک می‌گذارد و `--text` را هم پوشش می‌دهد. `DarkyClipboardProvider` یک provider read-only برای clipboard PNG و فایل‌های cache/shared است (FileProvider کامل برای `file://` نیست) و `open_url` اندروید `file://` را عمداً رد می‌کند.
  - [ ] DocumentsProvider (SAF) برای دسترسی فایل‌منیجرها و ادیتورهای اندروید به `/root`.
  - [ ] BroadcastReceiver / Intent handling (`ACTION_SEND`، ویجت و اجرای اختیاری در Boot). — فقط Activity filter مربوط به `RUN_COMMAND` وجود دارد؛ دریافت inbound `ACTION_SEND`، receiverهایی برای `RUN_COMMAND`/widget/Boot پیاده‌سازی نشده‌اند.
  - [x] `ConnectivityManager.registerDefaultNetworkCallback` و تغییر زندهٔ تم سیستم. — callback شبکه `nativeOnNetworkChanged` را صدا می‌زند و DNS مهمان را refresh می‌کند؛ `onConfigurationChanged` تغییر `uiMode` را به `nativeOnUiModeChanged` می‌دهد.
  - [ ] راهنمای Battery Optimization / تشخیص Phantom Process Killer (`ApplicationExitInfo`). — **جزئی:** راهنمای متنی و دکمه‌های تنظیمات برنامه/توسعه‌دهنده هست، ولی `ApplicationExitInfo` استفاده نشده است.
- [ ] بازطراحی نوار کلید (`draw_keybar`): پشتیبانی از ۲ ردیف / اسکرول افقی، کلیدهای `HOME`, `END`, `PGUP`, `PGDN`, `F1-F12`, `/`, `-`, `|`, `~`, `Shift`، تکرار کلید با نگه داشتن و فایل پیکربندی قابل ویرایش مشابه `termux.properties`. — **جزئی:** نوار کلید سه صفحه‌ای با swipe افقی و دکمهٔ `1/3` دارد؛ صفحه ۱ شامل `Esc`/`Ctrl`/`Alt`/`Tab`/arrows/`Copy`/`Paste`/`Kbd`، صفحه ۲ شامل `Home`/`End`/`PgUp`/`PgDn`/`Del`/`Ins`/`|`/`/`/`~`/`-`/`More` و صفحه ۳ شامل `F1-F6`/`Super`/`Hints`/`Zoom`/`Bcast`/`RO` است. `F7-F12`، `Shift`، `{`/`}`، `:`، hold-to-repeat و فایل config هنوز نیستند.
- [ ] پشتیبانی از دکمه‌های صدا (VolDown = Ctrl, VolUp = modifier). — هیچ هندلری برای VolumeDown/VolumeUp نیست.
- [ ] پیاده‌سازی Pinch-to-Zoom دو انگشتی و مدیریت لمس هم‌زمان چندانگشتی. — فقط touchهای تک‌انگشتی (scroll/select/mouse) وجود دارد.
- [ ] باز کردن URL با لمس، افزودن دکمه‌های Share و Open URL به نوار شناور انتخاب، و افزودن دکمه‌های ↑/↓/× به Search Bar و × به Palette و مدیریت/اسکرول تب‌های زیاد + کنترل لمسی Split Panes. — **جزئی:** باز کردن URL با tap ساده، دکمه‌های Share/Open URL/Select Output در نوار انتخاب، Search `↑`/`↓`/`×` و کنترل لمسی split handles انجام شده‌اند؛ اما پالت دکمهٔ `×` ندارد، تب‌های اضافه فقط بریده می‌شوند (scroll/list ندارد) و hit-box بستن تب همچنان `17.0 * s` است.
- [x] توسعهٔ هِلپر `darky`: افزودن `toast`, `notification`, `share`, `storage-get`, `battery-status`, `media-scan`, `dialog`. — همه اضافه شده‌اند به‌همراه `notification-cancel`, `network-info`, `vibrate`, `reload-settings`, `rc-intent-*` و symlinkهای هم‌خوان (۲۱ مورد)؛ پارسرهای مشترک در `helper_proto.rs` هستند و symlinkها هنگام نصب و `UpToDate` refresh می‌شوند.
- [x] بومی‌سازی کامل رشته‌های مخصوص موبایل در `i18n.rs` و پنهان کردن گزینه‌های بی‌اثر (Surface/Opacity تا زمان پشتیبانی از تصویر/شفافیت واقعی). — رشته‌های راهنمای اندروید EN/FA هستند و شفافیت/پس‌زمینه اکنون پیاده‌سازی شده است.
- [ ] مدیریت/پشتیبان‌گیری/بازنشانی Debian rootfs و نصب فایل terminfo اختصاصی `darky`. — **جزئی:** reset دو مرحله‌ای rootfs پیاده‌سازی شده است؛ backup/restore، نمایش حجم مصرفی دیسک و نصب فایل terminfo اختصاصی `darky` انجام نشده‌اند.

### فاز ۴: قابلیت‌های پیشرفته و مزیت رقابتی بلندمدت (v0.7+)

- [x] پشتیبانی از `o=z` (zlib)، `t=f`/`t=t` و حذف دامنه‌ای در Kitty Graphics + ارزیابی پشتیبانی اختیاری از Sixel. — در فاز ۲/۳ Handoff تکمیل شده است.
- [ ] افزودن `darky` CLI مدیریت SSH/SFTP یا بوکمارک هاست‌ها (الهام از ConnectBot/TermAI).
- [ ] بررسی بکند اختیاری اتصال به Debian VM بومی اندروید (AVF) روی دستگاه‌های دارای پشتیبانی در Android 16/17.
- [ ] بررسی یکپارچه‌سازی با Termux:X11 یا سرور نمایشی Wayland/X11/VNC برای اجرای اپ‌های گرافیکی Debian.
- [ ] راه‌اندازی استراتژی انتشار دوگانه (نسخهٔ F-Droid/GitHub و در صورت نیاز به Google Play، ادامهٔ پشتیبانی از API 36/W^X). — **جزئی:** هشدار `targetSdk` اندروید ۱۶ با ارتقا به `targetSdk=30` و بسته‌بندی proot/loader/talloc در `nativeLibraryDir` رفع شد و workflow انتشار GitHub وجود دارد؛ متادیتای F-Droid و ارزیابی Google Play انجام نشده است.

### چک‌لیست فازهای Handoff (برنامهٔ اصلی پیاده‌سازی)

- [x] **فازهای ۱ تا ۳ Handoff:** کیبورد Kitty، OSC 52/5522، OSC 66، OSC 99 و Kitty Graphics/Sixel.
- [x] **فاز ۴ Handoff:** Tasks 4.1 تا 4.4 (رندر procedural، فونت‌های fallback، BiDi، پس‌زمینه + Kawase blur).
- [x] **فاز ۵ Handoff:** OSC 133 hooks، exit-code gutter و output actions. — پارس OSC 133، prompt gutter، exit-code pill، انتخاب output block/Blocks و actionهای خروجی در کد تأیید شده‌اند.
- [x] **فاز ۶ Handoff:** profiles/OSC 50، broadcast input، monitors، read-only/tab colors/flow-control. — `apply_profile_change`، broadcast input، activity/finish/silence monitorها، read-only، tab colors و `Ctrl+S`/`Ctrl+Q` پیاده شده‌اند.
- [x] **فاز ۷ Handoff:** pane zoom/swap/rotate/equalize، block selection/word_chars، hints/long-press، search/export. — همه در کد موجودند.
- [x] **فاز ۸ Handoff:** quick commands/SSH manager، unicode/emoji picker. — quick commands/snippets، SSH host manager با `open_ssh_host()` و unicode/emoji picker با `resolve_glyph()` پیاده شده‌اند.
- [x] **فاز ۹ Handoff:** remote control protocol، Android share/pick/ZModem/OSC 22/10t، keybar. — ZModem bridge، OSC 22 pointer shapes، CSI 10t/11t، remote-control Intent، share/pick و keybar سه‌صفحه‌ای پیاده شده‌اند؛ شخصی‌سازی/hold-repeat keybar ذیل مورد 323 پیگیری می‌شود.
- [x] **فاز ۱۰ Handoff:** چک‌لیست نهایی regression/verification. — تست‌های نهایی offline در ۲۵ دسامبر ۲۰۲۶ موفق بودند: `cargo test --offline --workspace` (۲۵۹ تست)، `cargo check --offline --workspace --target aarch64-linux-android`، کامپایل Java با `javac -source 8 -target 8`، `bash -n`/`py_compile` و بررسی syntax هِلپر C با `cc -Wall -Wextra -Werror`.

---

## ۷. انتخاب معماری برای بستن شکاف با Termux

مهم‌ترین دوراهی معماری Darky Android این است که آیا کاملاً NativeActivity خالص بماند یا یک پوستهٔ نازک Java/Kotlin اضافه کند؟

- **اگر کاملاً NativeActivity خالص بماند:** سادگی بیلد حفظ می‌شود، اما نبود ForegroundService (زنده ماندن واقعی در پس‌زمینه)، نبود FileProvider (اشتراک فایل امن)، نبود DocumentsProvider (دسترسی SAF از ادیتورهای اندروید) و ناتوانی در دریافت NetworkCallback/RUN_COMMAND/نوتیفیکیشن‌های غنی همیشه پروژه را یک قدم عقب‌تر از Termux نگه می‌دارد.
- **پیشنهاد عملی:** افزودن یک لایهٔ Java بسیار کوچک (حدود ۲۰۰-۴۰۰ خط) مستقیماً داخل `packaging/android/src/` که بدون Gradle و صرفاً با `javac` و `d8` (هر دو داخل Android SDK موجودند) به `classes.dex` کامپایل و در APK اضافه شود (`android:hasCode="true"`، ارث‌بری یک کلاس `DarkyActivity extends NativeActivity`). به این ترتیب تمام هستهٔ ترمینال، رندرر wgpu، UI و لاجیک برنامه ۱۰۰٪ Rust و بدون Gradle باقی می‌ماند، ولی قفل تمام قابلیت‌های بومی اندروید (سرویس پس‌زمینه، نوتیفیکیشن، FileProvider، DocumentsProvider، NetworkCallback، تم سیستم و darky-api) باز می‌شود.

در کنار این تصمیم، اگر فقط سه اقدام بیشترین جهش محسوس را در کوتاه‌ترین زمان می‌دهند:

1. حذف/اصلاح `PROOT_NO_SECCOMP=1`
2. اصلاح باگ `remove_dir_all` روی `~/storage` و lifecycle (`suspended()` + بستن آخرین تب)
3. افزودن ForegroundService و بازطراحی نوار کلید لمسی (extra-keys) + دکمه‌های Volume

---

> **یادداشت:** این متن می‌تواند به‌صورت یک نسخهٔ PDF یا بررسی متمرکز روی یکی از ماژول‌ها (مثلاً پچ کامل `android.rs` یا `terminal.rs`) نیز ادامه یابد.
