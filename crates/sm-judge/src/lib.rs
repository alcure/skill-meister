//! Hybrid ACP and HTTP Judge/Curator engine and 2-layer prompt router for Skill Meister.

pub mod acp;
pub mod error;
pub mod http;
pub mod planner;
pub mod prompt_router;

pub use acp::{
    discover_acp_models, extract_agent_chunk_text, parse_models_from_session_new,
    resolve_acp_binary, run_acp_prompt,
};
pub use error::JudgeError;
pub use http::{fetch_http_models, has_api_key, read_api_key, run_http_prompt, save_api_key};
pub use planner::{
    ProjectSignals, apply_judge_plan, build_curate_plan, collect_project_signals,
    extract_json_object, run_curate_judge, run_project_auto_judge,
};
pub use prompt_router::{PromptJudgeResult, evaluate_prompt};
