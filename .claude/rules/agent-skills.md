---
paths:
  - "skills/**"
  - "rust/crates/sqlty-cli/build.rs"
  - "scripts/stage_skills.sh"
  - "docs/recipes/agents.md"
---

# Agent Skills

`skills/<name>/SKILL.md` (and its `references/`) are the Agent Skills, installed
through the plugin manifests (`.claude-plugin/`, `.codex-plugin/`,
`.cursor-plugin/`), `sqlty skill --install`, or library-skills from the packages, which
`scripts/stage_skills.sh` gives them at `.agents/skills/` before a build. `rust/crates/sqlty-cli/build.rs`
compiles them into the extension: rebuild it after editing one, or
`test_agent_skills_are_compiled_in` fails. A new skill gets a row in the table of
`docs/recipes/agents.md`.
