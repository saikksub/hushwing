# Models

## Voice isolation

DPDFNet-2 by Ceva, licensed under Apache-2.0 (see `LICENSE`). Unmodified, only renamed.
Source: https://huggingface.co/Ceva-IP/DPDFNet, code: https://github.com/ceva-ip/DPDFNet

| File here | Original | For |
|---|---|---|
| `full.onnx` | `onnx/dpdfnet2_48khz_hr.onnx` | normal recordings |
| `phone.onnx` | `onnx/dpdfnet2_8khz.onnx` | phone-quality recordings, nothing above 4 kHz |

## Voice rebuilding

`restore.onnx` is LavaSR v2 by Yatharth Sharma, licensed under Apache-2.0 (see `LICENSE`). It guesses the high part of a voice that a recording lacks.
Source: https://huggingface.co/YatharthS/LavaSR (`enhancer_v2`), code: https://github.com/ysharma3501/LavaSR
ONNX conversion: https://github.com/idocinthebox/LavaSR-ONNX-Embedded (`backbone.onnx` and `spec_head.onnx`, v1.0.0).

Changed for Hushwing: the two parts are joined, sizes are fixed at 320 frames, and the weights are stored as 16-bit numbers, which halves the file. LavaSR is based on Vocos (MIT, Copyright (c) 2023 Charactr Inc.).

All models are built into the program and run on the CPU. Nothing is downloaded.
