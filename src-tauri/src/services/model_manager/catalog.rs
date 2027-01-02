//! Built-in external model catalog constants & download manifests
//! (Whisper tiny.en ASR, BERT-mini UD Syntax ONNX, Helsinki-NLP OPUS-MT INT8).

/// 目录中唯一推荐的离线语音识别模型 ID。
pub const WHISPER_MODEL_ID: &str = "asr-whisper-tiny-en";

/// 模型所属类别（`local_models.category`）。
pub const WHISPER_MODEL_CATEGORY: &str = "asr";

/// 官方 Whisper tiny.en 预训练模型压缩包（约 118 MB，tar.bz2）。
/// 仅在用户点击“下载模型”时按需下载到应用数据目录，不随仓库/安装包分发。
pub const WHISPER_DOWNLOAD_URL: &str =
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-whisper-tiny.en.tar.bz2";

/// 未安装时展示的体积估算（MB，十进制，1 MB = 1,000,000 字节）。
pub const WHISPER_CATALOG_SIZE_MB: f64 = 112.0;

/// 目录展示名。
pub const WHISPER_DISPLAY_NAME: &str = "Whisper tiny.en";

/// 目录描述。
pub const WHISPER_DESCRIPTION: &str =
    "本地英语语音识别模型（约 112–118 MB），用于口语转写和读音检查。";

/// 本地句法分析模型 ID。
pub const SYNTAX_MODEL_ID: &str = "syntax-ud-en";

/// 句法分析模型类别。
pub const SYNTAX_MODEL_CATEGORY: &str = "syntax";

/// 句法分析模型展示名。
pub const SYNTAX_DISPLAY_NAME: &str = "句法分析模型（ONNX）";

/// 句法分析模型描述。
pub const SYNTAX_DESCRIPTION: &str = "本地英语句法分析模型（INT8 ONNX，约 15.5 MB，UD English EWT），用于「句式分析」页。未安装时使用 AI 接口或本地规则。";

/// 句法分析模型未安装时的估算体积（MB）。
pub const SYNTAX_CATALOG_SIZE_MB: f64 = 15.5;

/// 句法分析模型一键下载源（官方 Hugging Face 优先，失败自动切换国内镜像）。
pub const SYNTAX_DOWNLOAD_BASE_URLS: &[&str] = &[
    "https://huggingface.co/shawnwen-er/english-grammar-parser-bert-mini/resolve/main",
    "https://hf-mirror.com/shawnwen-er/english-grammar-parser-bert-mini/resolve/main",
];

/// 句法分析模型必需文件清单：`(相对路径, 预期字节数, 预期 SHA-256 或空)`。
/// 来自官方 `manifest.json`（shawnwen-er/english-grammar-parser-bert-mini，CC BY-SA 4.0）。
pub const SYNTAX_DOWNLOAD_FILES: &[(&str, u64, &str)] = &[
    (
        "model_int8.onnx",
        15_228_959,
        "c7bc795e9831952b4aaa4f39e263cbb990c2d31b0e775215a4fe8b47ea606478",
    ),
    (
        "config.json",
        1_209,
        "daf73981e4ec0003310ecd0d90238d60781f4251c0e2bb173c21bb69f3e2dfc3",
    ),
    (
        "labels.json",
        2_437,
        "14fc5ecddccd60eb7153473ba8632dd55614ae3b2dafcb7ce4a46deee755aeed",
    ),
    (
        "grammar_rules.json",
        5_527,
        "82465b4929dfe8ee0c5cd280cfb9b549dd2aaed5de58201a1c315c5bbe02d72e",
    ),
    ("manifest.json", 1_070, ""),
    (
        "tokenizer/vocab.txt",
        231_508,
        "07eced375cec144d27c900241f3e339478dec958f92fddbc551f295c992038a3",
    ),
    (
        "tokenizer/tokenizer_config.json",
        308,
        "6205108a1b99b910c4eca8a125a8295d14ec7216ff6de2c2cc63bb83f745ecf8",
    ),
];

/// 离线英译中 / 中译英模型（Helsinki-NLP OPUS-MT INT8 ONNX，Xenova）。
pub const OPUS_EN_ZH_MODEL_ID: &str = "opus-mt-en-zh";
pub const OPUS_ZH_EN_MODEL_ID: &str = "opus-mt-zh-en";
pub const TRANSLATION_MODEL_CATEGORY: &str = "translation";
pub const OPUS_CATALOG_SIZE_MB: f64 = 122.9;

pub const OPUS_EN_ZH_BASE_URLS: &[&str] = &[
    "https://huggingface.co/Xenova/opus-mt-en-zh/resolve/main",
    "https://hf-mirror.com/Xenova/opus-mt-en-zh/resolve/main",
];

pub const OPUS_ZH_EN_BASE_URLS: &[&str] = &[
    "https://huggingface.co/Xenova/opus-mt-zh-en/resolve/main",
    "https://hf-mirror.com/Xenova/opus-mt-zh-en/resolve/main",
];

/// `(远端相对路径, 本地保存文件名, 预期字节数, 预期 SHA-256 或空)`。
pub const OPUS_EN_ZH_FILES: &[(&str, &str, u64, &str)] = &[
    (
        "onnx/encoder_model_quantized.onnx",
        "encoder_model_quantized.onnx",
        52_899_742,
        "d3b7912bf6a9bd27e4c074c2df91d4ff3d5b4bc5f7f6c8d7cc9c805c98fbafee",
    ),
    (
        "onnx/decoder_model_merged_quantized.onnx",
        "decoder_model_merged_quantized.onnx",
        60_212_804,
        "023be4f841f4c47cd65fffcbaa81c0d99d7f7e0138f7ba0e03fa220a4e688aff",
    ),
    ("config.json", "config.json", 1_503, ""),
    ("generation_config.json", "generation_config.json", 293, ""),
    ("tokenizer.json", "tokenizer.json", 6_380_952, ""),
    ("tokenizer_config.json", "tokenizer_config.json", 282, ""),
    ("vocab.json", "vocab.json", 1_747_795, ""),
    ("source.spm", "source.spm", 806_435, ""),
    ("target.spm", "target.spm", 804_600, ""),
];

pub const OPUS_ZH_EN_FILES: &[(&str, &str, u64, &str)] = &[
    (
        "onnx/encoder_model_quantized.onnx",
        "encoder_model_quantized.onnx",
        52_899_742,
        "84d5e171b626bc8b6b220d022ac58696e9528c25deeacca62b5cbf4364547a99",
    ),
    (
        "onnx/decoder_model_merged_quantized.onnx",
        "decoder_model_merged_quantized.onnx",
        60_212_804,
        "c6b7f04ff1ba0fbd1bf6852599b4c0cad6fe512d57cd887f44ef36cf705424cb",
    ),
    ("config.json", "config.json", 1_389, ""),
    ("generation_config.json", "generation_config.json", 293, ""),
    ("tokenizer.json", "tokenizer.json", 6_381_339, ""),
    ("tokenizer_config.json", "tokenizer_config.json", 282, ""),
    ("vocab.json", "vocab.json", 1_747_906, ""),
    ("source.spm", "source.spm", 804_677, ""),
    ("target.spm", "target.spm", 806_530, ""),
];
