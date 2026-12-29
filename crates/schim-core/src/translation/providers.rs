//! Persisted order. The first three slots match the original single service.
//! Only endpoint capabilities belong here. Model IDs come from the user's
//! account or an explicit manual edit, never from a built-in suggestions list.
use crate::i18n::{self, Strings};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Directory {
    Manual,
    Compatible,
    DashScope,
}

pub struct Provider {
    label: fn(&Strings) -> &str,
    pub base: &'static str,
    pub directory: Directory,
}

impl Provider {
    pub fn label(&self) -> &'static str {
        (self.label)(i18n::t())
    }
}

pub const PROVIDERS: [Provider; 9] = [
    Provider {
        label: |t| t.tr_apple,
        base: "",
        directory: Directory::Manual,
    },
    Provider {
        label: |t| t.tr_azure,
        base: "",
        directory: Directory::Manual,
    },
    Provider {
        label: |t| t.tr_openai,
        base: "",
        directory: Directory::Compatible,
    },
    Provider {
        label: |t| t.tr_deepseek,
        base: "https://api.deepseek.com",
        directory: Directory::Compatible,
    },
    Provider {
        label: |t| t.tr_kimi,
        base: "https://api.moonshot.ai/v1",
        directory: Directory::Compatible,
    },
    Provider {
        label: |t| t.tr_openai_cloud,
        base: "https://api.openai.com/v1",
        directory: Directory::Compatible,
    },
    Provider {
        label: |t| t.tr_gemini,
        base: "https://generativelanguage.googleapis.com/v1beta/openai",
        directory: Directory::Compatible,
    },
    Provider {
        label: |t| t.tr_qwen,
        base: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        directory: Directory::DashScope,
    },
    Provider {
        label: |t| t.tr_glm,
        base: "https://open.bigmodel.cn/api/paas/v4",
        directory: Directory::Manual,
    },
];
