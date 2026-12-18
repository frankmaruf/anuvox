//! Prints, one per line as JSON, what Claude Code is told at each level, for trying the flags
//! on the real program without a login: cargo run --example claude_flags -- ALLOWED_DIR WORK_DIR

use anuvox_llm::{
    claude_assistant::{Access, ClaudeAssistant},
    claude_code::ClaudeCode,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let claude = ClaudeCode { binary: "claude".into(), config_dir: None, model: "haiku".into(), effort: String::new() };
    for (name, access, guard) in
        [("read-only", Access::ReadOnly, true), ("ask", Access::Ask, true), ("trusted", Access::Trusted, true), ("trusted-unguarded", Access::Trusted, false)]
    {
        let a = ClaudeAssistant::new(claude.clone(), access, vec![args[0].clone().into()], guard, args[1].clone().into());
        println!("{name}\t{}", serde_json::to_string(&a.flags()).unwrap_or_default());
    }
}
