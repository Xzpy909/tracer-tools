# Encode Inspector

Drop images, encode them with two encoders, and compare the results with an A | B slider. It is made for working on the
*-tracer encoders: they are compared with the encoders everybody uses, or with an older build of themselves. There is
no editing. The look, the decoders and the bindings for libaom, jpegli and libwebp come from Fae.

| Format | Tracer | Standard |
|---|---|---|
| WEBP | webp-tracer | libwebp |
| PNG | png-tracer | zlib level 9 (Fae's PNG writer), oxipng |
| JPEG | jpeg-tracer | jpegli, mozjpeg |
| AVIF | av1-tracer, av2-tracer (experimental) | aom, SVT-AV1-HDR |
| GIF | gif-tracer | the `gif` crate (NeuQuant) |

heic-tracer has no encoder yet, so it isn't here.

## Download

Get the zip from [Releases](https://github.com/Xzpy909/tracer-tools/releases), unpack all of it into a folder of its own and
start `EncodeInspector.exe`. There is nothing to install and it doesn't update itself. This is an early version for trying out.

- It needs 64-bit Windows 10 or 11, and a processor with SSE4.2 (about 2009 or newer). The page is shown with Microsoft's
  WebView2, which Windows 11 has. If no window opens on Windows 10, install the
  [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/).
- The program isn't signed, so Windows may say that it protected your PC from an unknown publisher. **More info › Run anyway**
  starts it. If you would rather not, build it yourself, see [Building](#building).
- Settings are saved next to the program, so the folder must be one that you can write to, not `Program Files`.
- **Tracers › Rebuild** needs [Rust](https://rustup.rs) with the MSVC build tools. Everything else works without it.

## Using it

Start `EncodeInspector.exe` and drop images or folders on it, or paste one with Ctrl+V. The format buttons at the bottom
put a standard encoder on A and the tracer on B. Each side can also have any other encoder, or the original.

- **Match size / Match score** find the quality at which a side comes closest to the other side's file size or
  SSIMULACRA 2 score. The quality numbers of two encoders don't mean the same, so compare after matching.
- **Process** (Ctrl+S) saves exactly the file you see next to its source, as `name_encoder_settings.ext`. Nothing is
  overwritten. **Process all** does it for the whole list, and says how large the files are together.
- Hold **A** or **B** to see one side alone, **\\** for the original. **X** swaps the sides. **0** fits the image, **1** shows
  its actual pixels, and the arrow keys change the image.

### SVT-AV1-HDR

Version 4.3.2 of [SVT-AV1-HDR](https://github.com/juliobbv-p/svt-av1-hdr), built from its source. It starts with what its README
recommends for still images, `--tune 3 --crf 30 --preset 4 --avif 1` (tune IQ, presets 2 to 6), with 4:4:4 and 10 bits.

- Quality 0 to 100 is CRF 70 to 0, so 57 is CRF 30. The number means something else than aom's: use **Match size**.
- Tune IQ was made with SSIMULACRA 2, so that score favors it. MS-SSIM, SSIM, VQ and PSNR are there to compare.
- An image needs at least 16 x 16 pixels (this version crashes on tiny ones), and at most 16384 x 8704.

### av2-tracer (experimental)

[av2-tracer](https://github.com/Xzpy909/av2-tracer) writes AVIF files with AV2, the successor of AV1. How such files look isn't
standardized yet, so most programs can't open them, and later versions of the inspector may not either. Keep the originals.

- The encoder is new and knows few of AV2's tools so far. Its sizes say nothing yet about what AV2 can do.
- The files are opened with av2-tracer's own decoder, because the usual ones can't read AV2. The colors are converted by the
  same code as those of the other AVIF files. The decoder is a fixed version (`crates\image\Cargo.toml`): **Rebuild** changes
  only the encoder.

### What the numbers mean

- Encodes run one at a time. The time is that of the encoder alone, without starting it or reading the image. Some
  encoders use several threads (aom, SVT-AV1-HDR, oxipng, png-tracer `Best`), the others one.
- Both files are opened with the same decoder: jpegli, image-webp, rav1d, png or gif. None of them is a tracer, so a
  file that only the tracers can read shows up as an error. The exception is AV2, see above.
- SSIMULACRA 2: 100 is identical, 90 is hard to tell from the original, 70 is good. Transparent images are scored on white.
- With [Vship](https://codeberg.org/Line-fr/Vship) 5, the graphics card computes SSIMULACRA 2, and also Butteraugli (3-norm at
  203 nits, 0 is identical, lower is better) and CVVDP (Full HD display, 10 is identical). The inspector looks for
  `libvship.dll` in `vship\` here and in a folder next to this one whose name starts with `FFVship`. Hold the mouse over the
  line to see which version it was. It is loaded with the first score, so close the inspector before replacing it.
- Without Vship, or when it fails, for example because the card is out of memory, fast-ssim2 computes SSIMULACRA 2 on the CPU.
  The two differ slightly, so scores of different programs are not compared with each other. On the CPU, images over 40
  megapixels are scored in strips to save memory, which can move the score by a few tenths.
- Images are opened with 8 bits per channel, and color profiles are copied to the files but not applied.

## Trying a new encoder build

The tracers are a program of their own, `encoders\tracers.exe`. **Tracers › Rebuild** gets the newest commits, builds it
in seconds and switches to it, without a restart. For each tracer you can enter

- a branch: `main`, or the branch of a pull request that isn't merged yet
- a commit: `5b92098`
- a folder on this computer: `D:\code\webp-tracer`, with changes that aren't committed

**Keep** copies the current build to `encoders\<name>.exe`. Its encoders stay in the list as `webp-tracer (<name>)`, so you
can put the build before a change on A and the one after it on B.

When an encoder gets a new option, add a line for it in `tracers\src\main.rs`. The controls follow from there.
Any other program that talks the way that file describes works as well: put it into the encoders folder.

## Building

`build.bat` needs Rust 1.88 or newer (https://rustup.rs, with the MSVC build tools), CMake and Perl. With nasm, AVIF is
several times faster. Rebuilding only the tracers needs just Rust.

```
cargo test --release --no-default-features --features simd     # the engine, with every encoder
cargo run --release --no-default-features --features simd --example serve -- 8765 IMAGES    # the page in a browser
cargo run --release --no-default-features --features simd --example score -- libvship.dll SOURCE ENCODED    # Vship against the CPU
```

`--debug` opens the web inspector.

`python package.py 0.2.0` makes the zip for a release out of what `build.bat` built.

## License

[MIT](../LICENSE). The programs contain other people's work under its own licenses, among them libaom, SVT-AV1-HDR, jpegli,
mozjpeg and libwebp. The zip has all of them in `THIRD-PARTY-LICENSES.txt`. This software is based in part on the work of the
Independent JPEG Group.
