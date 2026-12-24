# Camera

The SplashOS camera, written in Rust with GTK 4 and libadwaita, after GNOME
Snapshot. The code is new, and so is the way it gets its pictures: from the
kernel (Video4Linux), without GStreamer.

- **Photos** in the size the camera streams, up to Full HD; a camera's own
  JPEG is kept as it is.
- **Videos** with sound (Matroska: JPEG pictures and PCM sound, so recording
  costs next to nothing, but the files are large: up to 10 MB a second).
- **Translate** (Ctrl+T, or `splash-camera --translate`): text the camera
  sees, live in another language, painted over the original. The large button
  holds the picture still, a click on a translation copies it. All of it
  happens on the computer, with
  [splash-translate](https://github.com/MVDW-SplashOS/SplashKit); a language
  is downloaded once.
- **Countdown** of 3 or 10 seconds, a mirrored preview, several cameras,
  cameras that are plugged in or out.

Photos go to `Pictures/Camera`, videos to `Videos/Camera`.

Not there yet: cameras of laptops that only work with libcamera (Intel
IPU6), QR codes, smaller video files.

| File | What |
|------|------|
| `src/stream.rs` | the thread that runs the camera and writes the files |
| `src/mkv.rs` | the Matroska writer |
| `src/sound.rs` | the microphone, through `pw-record` |
| `splash-v4l` in [SplashKit](https://github.com/MVDW-SplashOS/SplashKit) | finding cameras, and their pictures as RGB and JPEG |
| `src/preview.rs` | the widget with the picture |
| `src/translate.rs` | reads and translates while the camera goes on |
| `src/gui.rs` | the window |

The tests use the kernel's virtual camera when there is one:
`sudo modprobe vivid n_devs=2`. Without one, a JPEG file can be the camera:
`SPLASH_CAMERA_PICTURE=tests/sign.jpg splash-camera`.

Space or Enter takes the picture, Ctrl+Tab is the next camera.

## Building

```sh
cargo build --release
```

Needs GTK 4.12+ and libadwaita 1.5+. On SplashOS that libadwaita is
[SplashAdwaita](https://github.com/MVDW-SplashOS/SplashAdwaita), a drop-in
replacement: the app gets the SplashOS look from it without any code of its
own. To see that look on another distribution, build against SplashShell's
`.devdeps` (see its README).

`packaging/` is the SplashBuilder recipe. `.github/workflows/package.yml`
publishes the source tarball with the vendored crates as
`v<version>`. For `configuration/upstream-sources.yml`:

```yaml
splash_camera:
  url: "https://github.com/MVDW-SplashOS/SplashCamera/releases/download/v{VERSION}/splash_camera-{VERSION}.tar.xz"
  subdir: true
```

## Tests

```sh
cargo test --lib
env -u WAYLAND_DISPLAY GDK_BACKEND=x11 xvfb-run -a cargo test --test gui
```

The GUI test opens the real window; without unsetting `WAYLAND_DISPLAY` it
would open on your own desktop. Behind `--`, `picture` runs it with a file as
the camera, and `translate` tests translating; that needs models, in
`SPLASH_TRANSLATE_DATA=<dir>` (`~/.local/share` after downloading Dutch). `SPLASH_SHOTS=<dir>` saves pictures of it.

## License

GPL-3.0-or-later.
