# 0021. Natural-language queries in the playground

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

The playground turns a question into a query with a small model running on the visitor's CPU. Quality, speed and licence all limit the choice. Prompt content that looks helpful can lower accuracy, so choices are made by measurement.

## Decisions

- The playground offers Qwen2.5 Coder 1.5B with the `rules` prompt (29 of 36 exact at 23 s a question on CPU) and Coder 0.5B with `examples` (21 at 14 s), picked by `scripts/ask_eval`. Coder 3B scored 31 but is under the Qwen Research License; Qwen3, Qwen3.5, Gemma 3 and Llama 3.2 scored 3 to 19. [docs/assets/playground/ask.js:7](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/ask.js#L7)
- The prompt does not include `queries.py` (`llm.around`): in the eval it lowered exact answers from 14 to 11 of 20 for Coder 1.5B and from 12 to 5 for Coder 0.5B. [docs/assets/playground/playground.js:1009](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/playground.js#L1009)
- The stale-rewrite diagnostic is not sent back to the model, because a bare `--sql` string is what the model is expected to write and its being unwrapped is not a problem. [docs/assets/playground/ask.js:32](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/ask.js#L32)
- The ask eval runs Chromium with a persistent profile, because a fresh context's storage quota is too small to cache 1 GB+ models, and serves COOP/COEP headers so wllama can use threads. [scripts/ask_eval/evals.py:252](https://github.com/jirikuncar/sqlty/blob/92f4106/scripts/ask_eval/evals.py#L252)

## Consequences

A model or prompt change is made with a new `scripts/ask_eval` run and its scores recorded here. A model's licence must allow redistribution in the playground.
