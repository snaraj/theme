<div align="center">

# theme

Preview a wallpaper and match your terminal to its colors on macOS or Linux.

**[Get theme](#get-theme)** · [First preview](#first-preview) · [Terminals](#terminals) · [System support](#supported-operating-systems) · [Performance](#build-and-test)

![Kitty showing wallpaper previews, search results and the matching terminal colors](docs/showcase.png)

*The preview shows an older release. For a web image, use [`theme set <link>`](#network) in place of `theme url`.*

</div>

Search your images by color, size or name. Preview the 16-color palette,
then apply it with the wallpaper or change just the desktop.

<a id="install"></a>

## Get theme

On macOS or Linux with Homebrew 6, trust the formula and install it.

```sh
brew trust --formula snaraj/theme/theme
brew tap snaraj/theme https://github.com/snaraj/theme
brew install snaraj/theme/theme
```

For Debian or Ubuntu, download the matching `.deb` from
[Releases](https://github.com/snaraj/theme/releases/latest) and run
`sudo apt install ./theme_*.deb` in a folder with just that package.
For Fedora or RHEL, use `sudo dnf install ./theme-*.rpm` with the matching RPM.
Check the [platform table](#supported-operating-systems) for other options.

<a id="use"></a>

## First preview

Point `theme` at a folder of images you already have. Replace the example
directory with yours. The default library is `~/.config/wallpapers`.

```sh
export THEME_WALLPAPER_DIR="$HOME/Pictures/Wallpapers"
theme status
theme list
theme browse --all
```

In the browser, use **Left** and **Right** to preview a picture.
Type `quit` and press **Return** to leave without changing your desktop.
Only typing `apply` and pressing **Return** applies the selection.

**Before applying**, note your current wallpaper and save any terminal
settings you want to restore. On macOS 14 and later a change can affect
all Spaces on every display and the default for new Spaces. Screensaver
choices stay intact. For a trial with a name from `theme list`, run

```sh
THEME_NO_APPLY=1 theme set "mountains.jpg"
```

Run without `THEME_NO_APPLY` to apply it. Add `--desktop-only` to leave
terminal colors alone. To go back, reapply the previous image or restore
your desktop and terminal settings separately. If just one part changes,
check `theme status` before retrying. Desktop integration needs a supported
helper such as `wallpaper`, `feh` or GNOME.

## Browse wallpapers

```sh
theme browse                           # resume your search
theme browse ocean --color blue
theme browse --all --coverage 0.9 --min-width 2560 --aspect 16:9
theme preview -v "mountains.jpg"        # include metadata
theme index                            # prepare palettes and search metadata
```

| In the browser | Action |
| --- | --- |
| Space, Page Down or Page Up | Change page |
| Home or End | Jump to the first or last page |
| `select 3` | Preview the image with ID 3 |
| `favorite`, `favorites`, `history` | Save a selection or revisit earlier picks |
| `query mountains`, `shuffle` | Change the search or order |
| `calmer`, `similar`, `different` | Rank by texture or average color distance |
| `?`, `quit` | Show help or leave |

Navigation keys work on an empty line. **Escape** clears typed text.
Piped input or output gives one page without applying a wallpaper.
Search, favorites and history stay in the local cache. The metadata
index holds up to 16 MiB and may keep only a subset of a large library.

See `theme help` for random selection, downloads, rotation, extension,
renaming and removal. Generate completions offline with
`theme completions bash`, `zsh`, `fish` or `nushell` as the shell argument.
For Kitty layouts, see the [example workspace](examples/kitty-workspace.conf).

## Terminals

- **Kitty** shows the images and swatches. Live recoloring uses Kitty's
  remote-control socket. Future windows use `current-theme.conf`.
  In tmux inside Kitty, images require `set -g allow-passthrough on`.
- **Alacritty** can import `~/.config/alacritty/theme-colors.toml` once
  and reload subsequent changes.
- **Other terminals** receive OSC color sequences. Screen and Zellij
  don't display image previews. `NO_COLOR` disables swatch colors.

If a preview shows only names and colors, check Kitty support and image
helpers. If text is hard to read, increase terminal opacity. The contrast
filter samples a 16 × 16 grid. Cropping, transparency and applications
that draw their own colors can change the result.

## Environment

| Variable | Effect |
| --- | --- |
| `THEME_WALLPAPER_DIR` | Colon-separated folders. Downloads go to the first existing folder. |
| `THEME_CACHE_DIR` | Palette and search cache, normally `~/.cache/theme` |
| `THEME_CONTRAST` | Target from 1 to 21, default 4.5 |
| `THEME_OPACITY` | Override opacity from 0 to 1 for dynamic Kitty configurations |
| `THEME_NO_APPLY` | Any nonempty value skips desktop and terminal changes |
| `THEME_NO_UPDATE_CHECK` | Hide the cached notice and skip the live version check |

Exit codes are 0 for success, 1 for refusal and 141 for a closed output pipe.

**Dry-run limits.** `THEME_NO_APPLY` does not prevent downloads, image
transformations, renames, removals or binary updates. Keep originals and
check the selected file before changing it.

## Network

Local browsing, help, completions and `theme -V` work offline.
`theme get` or `theme set` with a link can follow redirects and fetch a
page's preview image. Source URLs can persist in file metadata. `theme unsplash` contacts Unsplash for lookup,
image download and download reporting. Keep credentials out of commands.

`theme version` checks GitHub for a release. `theme update` verifies
`SHA256SUMS` before replacing a standalone binary. For a managed copy,
use your package manager. To put a verified copy in a **new** location,
run `theme upgrade --binary ~/.local/bin/theme` with the parent directory
already present. Existing files and symlinks are refused. Check `PATH`
if more than one copy is installed.

### Supported operating systems

The [release downloads](https://github.com/snaraj/theme/releases/latest)
include `SHA256SUMS` and tarballs for macOS and glibc Linux on arm64 and
x86_64. Match the OS and architecture, verify the archive against the
checksum, then put the extracted `theme` executable on your `PATH`.
To build from source, use `cargo install --git https://github.com/snaraj/theme --locked`.

| Platform | Coverage and limits |
| --- | --- |
| macOS, Apple Silicon and Intel | Native release smoke tests. Homebrew runs on macOS. Physical Spaces need separate checks. |
| Ubuntu 22.04 and 24.04, Debian 12, Fedora | Both architectures, native packages and container tests. Linux Kitty tests use a virtual display. |
| Arch Linux x86_64 | Tarball or source. Optional container smoke test. |
| Alpine 3 x86_64 | Build from source with musl. The glibc updater refuses this target. |
| NixOS x86_64 | Nix builds and updates the package. VM tests include shell completions. |

Linux packages enforce their runtime library requirements. Windows, Snap
and Flatpak are unsupported. See the [CI matrix](.github/workflows/ci.yml)
for the distinction between release binaries and source tests.

## Build and test

```sh
cargo build --locked --release
cargo test --workspace --locked
tests/boundary.sh
```

The [performance harness](tests/performance.py) compares commands built
with the same compiler and release profile. Each batch alternates 63 warm
pairs and nine pairs with fresh application caches. The OS file cache
can stay warm. CI checks warm median and p95, and cold median. Cold p95
is diagnostic. The paired bootstrap uses 99.9% confidence, a 2% floor
and repeat votes across up to three batches.

New commands have synthetic stall limits of 500 ms warm and 3 s cold.
These are budgets. Identical binaries establish no speedup. Timing covers
command execution and excludes desktop changes and network latency.

Run `THEME_PERF_BASE="$(git rev-parse origin/main)" tests/performance-ci.sh`
from a feature branch. The CI artifacts include `results.json` and
`rendering.html`. See [release requirements](AGENTS.md#ci-and-releases)
for preparation and publication.
