# Voice isolation models

DPDFNet-2 by Ceva, licensed under Apache-2.0 (see `LICENSE`). Unmodified, only renamed.
Source: https://huggingface.co/Ceva-IP/DPDFNet, code: https://github.com/ceva-ip/DPDFNet

| File here | Original | For |
|---|---|---|
| `full.onnx` | `onnx/dpdfnet2_48khz_hr.onnx` | normal recordings |
| `phone.onnx` | `onnx/dpdfnet2_8khz.onnx` | phone-quality recordings, nothing above 4 kHz |

Both are built into the program and run on the CPU. Nothing is downloaded.
