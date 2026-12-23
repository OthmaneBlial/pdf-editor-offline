# Desktop packages

```sh
cargo build --release --locked -p pdf-editor-offline-native -p pdf-editor-offline-cli
python3 packaging/package.py packages
```

| System | Result | Needs |
| --- | --- | --- |
| Linux | `.deb` and `.AppImage` | `dpkg-deb`, `mksquashfs`, a network for the AppImage runtime |
| macOS | `.dmg` | Xcode command line tools |
| Windows | `.zip`, and `.msi` when WiX 3 is installed | WiX 3 |

Every package holds the desktop program, the command line program, the license and the
notices of all included software and fonts. `SHA256SUMS-*.txt` lists the checksums.

- The packages have no developer signature. Windows and macOS warn before the first start.
- The AppImage runtime is a pinned release, checked against its SHA-256.
- The `.msi` installs for the current user without administrator rights. The program is
  offered under "Open with"; it does not become the default PDF application by itself.
- The `.deb` needs glibc 2.35 or later when built on Ubuntu 22.04, as the workflow does.
- On macOS the program does not receive files from "Open with"; open them from its menu.

The workflow `native-desktop.yml` builds the packages, installs or opens each one, and on
Linux uses the real window through [`linux/smoke.sh`](linux/smoke.sh).
