# splash-camera - SplashOS Camera. Needs gtk4, splash_adwaita.
# Crates are vendored in the release tarball: offline build.
# Runtime tools: pw-record (PipeWire): sound in videos.
export CARGO_HOME="$PWD/.cargo-home"
cargo build --release --offline

install -v -D -m755 target/release/splash-camera /usr/bin/splash-camera
install -v -D -m644 data/com.splashos.Camera.desktop /usr/share/applications/com.splashos.Camera.desktop
install -v -D -m644 data/com.splashos.Camera.svg /usr/share/icons/hicolor/scalable/apps/com.splashos.Camera.svg

# an older cache would hide the icon
gtk4-update-icon-cache -qtf /usr/share/icons/hicolor
