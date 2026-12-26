# pigment

Pigment derives terminal colors from a wallpaper. It returns a palette and
formats it for Kitty, Alacritty or OSC. The `theme` CLI applies those colors.

To print a Kitty configuration from the workspace root, pass an image path,
opacity and target contrast ratio to the example program.

```sh
cargo run --release -p pigment --example derive -- wallpaper.jpg 0.9 4.5
```

The example blends the terminal background with the image average. For the
same contrast adjustment as `theme`, use `Palette::floor_for_image` instead.

## Pipeline

```
image file ──decode──▶ ≤128×128 block-mean grid + full-res average
           ──extract─▶ k-means++ clusters (seeded, deterministic)
           ──derive──▶ 16 ANSI slots + fg/cursor (hue-archetype mapping)
           ──floor───▶ adjust text and cursor colors for contrast
           ──emit────▶ kitty conf | alacritty TOML | OSC sequences | cache text
```

- **Decoding** uses the image signature first, with the extension as a
  fallback. The decoder uses the default 512 MiB allocation limit and a
  16,384 px limit on each edge. The full-resolution image supplies the
  average and channel bounds as well as the analysis grid.
- **Extraction** runs k-means++ on at most 16,384 samples. The default
  SplitMix64 seed makes the palette reproducible for the same image and
  options.
- **Derivation** assigns ANSI slots 1–6 to red, green, yellow, blue, magenta
  and cyan. If a cluster is missing, Pigment synthesizes the corresponding
  hue. Near-monochrome images use a luminance ramp. Select light or dark
  mode explicitly with `ModePref`, or use `Auto` to choose from the image.
- **Contrast** adjustment uses `floor_against` for a known background. For a
  translucent terminal, `floor_for_image` includes the solid background and the image's
  channel bounds blended at the requested opacity. If the target cannot be
  met across that range, it returns a palette adjusted for the solid
  background and an `achievable` flag of `false`. Both methods adjust slots
  1–15, foreground and cursor. Slot 0 stays unchanged. Only a `Floored`
  palette exposes the terminal emitters.
- **Caching** with `cached_derive` stores a plain-text `pigment3` record keyed by
  image identity, derivation options and engine version. A valid hit skips
  image decoding. An unreadable record triggers a new derivation. Apply
  contrast after loading the palette so changes in opacity take effect.

## Measured (Apple Silicon, release build)

criterion (`cargo bench -p pigment --bench stages`), synthetic 4K PNG:

| stage | time |
| --- | --- |
| derive, uncached | 32.7 ms |
| derive, cached | 25.7 µs |
| floor (16 colors) | 22.4 µs |
| emit (all four formats) | 11.3 µs |

hyperfine, real 4K photograph (JPEG), all tools uncached, 8 runs:

| tool | mean | vs pigment |
| --- | --- | --- |
| pigment (derive + floor + emit) | 177.5 ms | 1× |
| pywal ladder (`wal -n … --backend colorz --contrast 4.5`) | 1.184 s | 6.7× slower |
| wallrust v1.0.5 (`-f`) | 16.73 s | 94× slower |

These historical measurements describe the fixtures and machine above. A
cache hit avoids JPEG decoding.

## Outputs and attribution

`to_kitty` and `to_alacritty` return configuration text. `to_osc` returns
terminal escape sequences. Pigment has no template engine, HTML preview
or desktop detection. It runs without external image-processing commands.

The fixed accent-curve ladder and dark/light sort by WCAG relative
luminance derive from [wallrust](https://github.com/prime-run/wallrust),
© prime-run, MIT license.

## Dependencies

`image` decodes JPEG, PNG, WebP, GIF, BMP and TIFF. `rustix` provides
filesystem operations for the cache. `criterion` is used for development
benchmarks only. The workspace denies unsafe Rust.

## Invariants the tests pin

- Identical bytes and `Options` produce the same palette.
- Contrast adjustment preserves the background and covers the cursor.
  When the target is unreachable on a single background, the stronger
  of the black and white endpoints wins.
- Grayscale art derives a usable ramp, including on flat gray images.
- ANSI slots 1-6 are pairwise distinct on multi-color art.
- A cache hit matches a fresh derivation. Changes to image identity or a
  corrupt record force a new derivation.
