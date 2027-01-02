# Third-party material in the engine

The engine itself is AGPL-3.0-or-later. Some of its source files follow the code of other projects, and it downloads models on first use. The
Rust libraries it is built from, and the C code in them, are listed with their licenses in `licenses/rust-libraries.txt`, which
`tools/build-core/build.ts` writes from `Cargo.lock`.

| What | From | License |
|---|---|---|
| `src/picture/` (except `page.rs`): blurs, resizing, turning, outlines, strokes and filling holes, with the results of OpenCV 5.1 | OpenCV, Copyright (C) 2000-2008 Intel Corporation, 2009-2011 Willow Garage Inc. and others, https://opencv.org | Apache License 2.0 |
| `src/picture/inpaint.rs` | The crate `opencv-no-c-photo` 0.1.0, a transcription of OpenCV's `inpaint.cpp`; changed as the file says | Apache License 2.0 |
| `src/ocr/rapid*.rs`: the steps before and after the OCR models | RapidOCR 3.10, RapidAI, https://github.com/RapidAI/RapidOCR | Apache License 2.0 |
| The models `PP-OCRv6_det_small` and `PP-OCRv6_rec_small`, downloaded from RapidOCR's model store | PaddleOCR, PaddlePaddle Authors, https://github.com/PaddlePaddle/PaddleOCR | Apache License 2.0 |
| BabelDOC, linked as the crate `babeldoc-engine` | funstory.ai and contributors, https://github.com/funstory-ai/BabelDOC | AGPL-3.0 |
| MuPDF, linked as the crate `mupdf` | Artifex Software, https://mupdf.com | AGPL-3.0 |
| Droid Sans Fallback, linked as the crate `mupdf-fonts-droid`: reads and draws Chinese, Japanese and Korean fonts that are not in the PDF | The Android Open Source Project, Copyright (c) 2005-2008 | Apache License 2.0 |
| ONNX Runtime | Microsoft, https://github.com/microsoft/onnxruntime | MIT; the code of others in it: `ONNX-Runtime-ThirdPartyNotices.txt` |
| Noto Sans, Noto Serif and Go Noto Kurrent, which draw the translation | The Noto Project Authors, https://github.com/notofonts | SIL Open Font License 1.1 |
| Source Han Sans, which draws signs and the characters of East Asia; its Japanese fonts are downloaded | Adobe, https://github.com/adobe-fonts/source-han-sans | SIL Open Font License 1.1 |

MuPDF draws JPEG images with the library of the Independent JPEG Group: this software is based in part on the work of the Independent JPEG Group.

The texts of these licenses are in the folder `licenses` beside this file; the AGPL is in the packages of the app, and at the root of the
repository.
