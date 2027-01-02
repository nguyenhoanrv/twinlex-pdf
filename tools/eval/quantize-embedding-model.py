#!/usr/bin/env python3
"""Make the int8 embedding model served from the model Release.

Dynamic int8 quantization of the fp32 `onnx/model.onnx` of intfloat/multilingual-e5-small
(MIT, revision 614241f622f53c4eeff9890bdc4f31cfecc418b3). Unlike the upstream
`model_qint8_avx512_vnni.onnx` it does not depend on AVX512-VNNI, and it indexes a
634-page book about 1.8x faster on arm64.

    uv run --project tools/eval --group quantize python tools/eval/quantize-embedding-model.py model.onnx model-int8.onnx
"""

import sys

from onnxruntime.quantization import QuantType, quantize_dynamic

if len(sys.argv) != 3:
    sys.exit(__doc__)
quantize_dynamic(sys.argv[1], sys.argv[2], weight_type=QuantType.QInt8)
