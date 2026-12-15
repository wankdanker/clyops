
### Downloads

| | |
| --- | --- |
| **clyops runner** | Linux: `.deb`, `.rpm` or `.AppImage` (x64 `amd64`/`x86_64`, arm64 `arm64`/`aarch64`) · macOS: `_universal.dmg` · Windows: `_x64-setup.exe` or `_x64_en-US.msi` |
| **clyops-dispatch**, **clyops-each** and **clyops-config** | `clyops-dispatch-<version>-<platform>.tar.gz` (Linux x64/arm64, macOS universal) or `-windows-x64.zip`, with all three binaries |
| **C** | `libclyops-<version>-<platform>.tar.gz` (static library + header) or `-src.tar.gz` |
| **Bash** | `clyops.sh` |
| **JavaScript / TypeScript** | `clyops-<version>.tgz` (`pnpm add ./clyops-<version>.tgz`) |
| **Python** | `clyops-<version>-py3-none-any.whl` or the sdist |
| **Rust** | `clyops-<version>.crate` |
| **Ruby** | `clyops-<version>.gem` (`gem install ./clyops-<version>.gem`) |
| **Java** | `clyops-<version>.jar` |
| **Go** | `go get github.com/wankdanker/clyops/packages/go@v<version>` |

`SHA256SUMS` lists a checksum for every file.

The runner installers are not signed with a paid certificate yet. On macOS, right-click the app
and choose **Open** the first time (or run `xattr -dr com.apple.quarantine "/Applications/clyops-runner.app"`).
On Windows, choose **More info → Run anyway** in the SmartScreen prompt.
