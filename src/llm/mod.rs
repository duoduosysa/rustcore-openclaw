// LLM module — LLM provider abstraction layer.
// Will contain: provider trait, ollama, openai, anthropic, router.

pub mod anthropic;
pub mod cooldown;
pub mod model_catalog;
pub mod ollama;
pub mod openai;
pub mod provider;
pub mod router;
