# Video Encode Inspector

Compares your av1-tracer with aom and SVT-AV1 on any video, and lists the moments that are worth a look.

## Start

Double-click `Video Encode Inspector.bat`, or drop a video on it. If your Python does not have
PyAV, NumPy and pywebview, the first start installs them into `.venv`. Python 3.11 or newer, FFmpeg and FFVship are needed. FFVship is found in the folder
next to this one; other places can be set under **Encoders**.

## Encoders

Every program in the `encoders` folder whose name starts with `av1enc`, `aomenc` or `SvtAv1EncApp` is an encoder. To use
a new aom, replace `aomenc.exe`. To compare two versions, give one a name behind it, such as `aomenc-3.13.exe`. The app
sees the change within two seconds. While a program is missing, the aom or SVT-AV1 inside FFmpeg is used and marked
(FFmpeg); that SVT-AV1 is not the HDR fork. av1-tracer can also be built from a branch, a commit or a folder under **Encoders**.

## How it compares

- **Clip.** A clip is stored without loss as 10-bit 4:2:0 (FFV1). *Use as is* takes the whole video, without a copy if
  it has a form that all encoders take. Every encoder gets the same 10-bit frames.
- **Match size** (or score). av1-tracer encodes with your quantizer. Then the quality of aom and SVT-AV1 is searched
  until their size (or SSIMULACRA 2) is the same. *As set* leaves all settings as they are.
- **Speed** of av1-tracer goes from 0 (smallest files) to 9 (least time), and 2 is its default. The slider ends at the highest
  speed that the build knows: older ones stop at 7, or have none.
- **Key frames.** All encoders may go 240 frames without one, which is what av1-tracer does. *More options* are added
  to the command line behind the app's own, so they can change that.
- **Size** counts only the video data, without the container. **Time** includes reading the clip, and all passes.

## The regions

Each rule compares a frame with the rest of the clip, so they work for good and bad encodes alike.

| Reason | What it finds |
| --- | --- |
| Behind rivals | the 10% of frames where av1-tracer is the furthest under the better of the others (SSIMULACRA 2) |
| Weak frame | the 5% with the lowest scores |
| Local damage | the 5% whose worst spot stands out the most from the rest of the frame (Butteraugli) |
| Sudden change | the largest jumps between two frames, at least 1.5 points, away from cuts |

The 20 strongest are kept, and at least one of every shot. The numbers are in `RULES` in `inspector/regions.py`.
On the worst frame of a region, red squares show the three blocks that lost the most.

## Keys

`N` `P` next and previous region, `Space` play it in a loop, `←` `→` one frame, `M` add this frame, `X` swap A and B,
hold `A`, `B` or `\` for one side or the original, `0` fit, `1` 100%, `Tab` switch sides without the split,
`Ctrl+O` open, `Ctrl+Enter` encode.

## Files

Clips and encodes are kept in `work`, so nothing is encoded twice. **Encoders > Delete old ones** removes them.
Every start writes a log to `work/logs`, and the newest 20 are kept. After a crash, the last one says what was going on.
`python -m unittest discover tests` runs the tests.
