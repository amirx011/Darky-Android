# MASTG attacker test fixture

`attacker/` contains the source of the tiny debug-signed `dev.darky.attacker`
APK used for internal dynamic MASTG-style checks.

It is **not** part of the Darky build or release pipeline and must never be
signed with the release key or shipped. It is kept here so the checks can be
reproduced.

## Build (Linux, Android SDK platform 36 and build-tools 37.0.0)

```sh
BT="$HOME/Android/Sdk/build-tools/37.0.0"
AJ="$HOME/Android/Sdk/platforms/android-36/android.jar"
D="$(mktemp -d)"
mkdir -p "$D/classes" "$D/dex"
javac -source 8 -target 8 -Xlint:-options -bootclasspath "$AJ" -classpath "$AJ" \
  -d "$D/classes" $(find tests/mastg/attacker/src -name '*.java')
"$BT/d8" --min-api 26 --lib "$AJ" --output "$D/dex" \
  $(find "$D/classes" -name '*.class')
"$BT/aapt2" link -o "$D/base.apk" -I "$AJ" \
  --manifest tests/mastg/attacker/AndroidManifest.xml
(cd "$D/dex" && zip -q -j "$D/base.apk" classes.dex)
"$BT/zipalign" -f 4 "$D/base.apk" "$D/aligned.apk"
"$BT/apksigner" sign --ks "$HOME/.android/debug.keystore" \
  --ks-pass pass:android --key-pass pass:android \
  --ks-key-alias androiddebugkey --out "$D/attacker.apk" "$D/aligned.apk"
adb install -r "$D/attacker.apk"
```

Build a current Darky APK from the working tree first, install it with
`adb install -r`, and use a physical device or Waydroid for local manual
checks. Do not use an SDK AVD locally; CI has a separate headless emulator job
for scripted smoke tests. Force-stop `dev.darky.attacker` before each scenario
so `am start` does not reuse a top-most Activity instance.

## Modes

Start the Activity with `am start -n dev.darky.attacker/.AttackActivity --es
mode <mode>`:

| Mode | Purpose |
|---|---|
| `doc_no_grant` | Query/open `DarkyDocumentsProvider` IDs without a SAF grant |
| `fileprovider_no_grant` | Open `DarkyClipboardProvider` without a URI grant |
| `spoof_intents` | Send disabled/wrong-token `RUN_COMMAND`, spoofed exit/notification intents, and implicit RC broadcast |
| `share_small` | Share a 6-byte stream through the attacker provider |
| `share_oversize` | Share a 129 MiB stream through the attacker provider |
| `share_traversal` | Share with a `../../../../sdcard/Download/...` display name |
| `rc_send` | Send a valid `SendText` RC JSON command; requires extras `--es token <token>` and optionally `--es via receiver|activity` |
| `receiver_abuse` | Send explicit `BOOT_COMPLETED` / `APPWIDGET_UPDATE` broadcasts to Darky's exported receivers |
