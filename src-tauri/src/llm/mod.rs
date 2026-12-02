mod cache;
mod client;
mod compile;
mod passive;
mod watch;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub use crate::passive_rules::build_local_passive_suggestion;

#[cfg(test)]
pub use cache::compile_task_smart;
pub use cache::{compile_task_smart_with_storage, ParseCache};
pub use client::{fetch_llm_models, has_usable_llm_config, test_llm_connection};
#[cfg(test)]
pub use compile::{build_system_prompt, compile_natural_language, extract_json_object, parse_llm_task_json};
#[cfg(test)]
pub use passive::evaluate_passive_intent;
pub use passive::evaluate_passive_intent_guarded;
pub use watch::{evaluate_watch_condition, WatchLlmVerdict};
