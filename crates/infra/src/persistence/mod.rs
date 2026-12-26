//! Adapter persistence (JSON files).

pub mod json_group;
pub mod json_memory;
pub mod json_transcript;
pub mod json_usage;

pub use json_group::JsonGroupRepository;
pub use json_memory::JsonMemoryRepository;
pub use json_transcript::TranscriptCache;
pub use json_usage::JsonUsageRepository;
