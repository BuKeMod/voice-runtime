# Agent Instructions

These instructions apply to all tasks in this repository.

## Engineering Principles

- Follow KISS and YAGNI. Keep dependencies to a minimum.
- Prefer simple, explicit, maintainable code.
- Make the smallest complete change that satisfies the task.
- Preserve existing behavior and unrelated changes.
- Avoid abstractions for hypothetical future needs.

## Scope Control

- Work only on the requested task and approved phase.
- Avoid unrequested features, unrelated refactors, and unrelated dependency upgrades.
- Keep Phase 0 closed. Start a new phase only after explicit approval.
- Ask before making major architectural decisions or breaking changes.
- Resolve minor implementation details independently.

## Context and Token Efficiency

- Read only files relevant to the current task. Use targeted searches and read only the relevant sections of large files and logs.
- Revisit unchanged files only when needed. Load only relevant skills and documentation.
- Minimize unnecessary tool calls, redundant analysis, repeated validation, and verbose reporting.
- Use `PLAN.md` for phase requirements and `HANDOFF.md` when resuming work.
- Preserve correctness and security when reducing context or tool use.

## Testing

- Run targeted tests during implementation.
- Run broader tests when shared behavior changes or when completing a phase.
- Repeat successful checks only when relevant inputs change.
- Never fabricate test results, benchmarks, or verification evidence.
- Report environmental limitations and unresolved failures.

## Project Constraints

- Keep the runtime local-first and CPU-first.
- Support macOS, Windows, and Linux.
- Keep the core independent of microphones, speakers, and client applications.
- Support replaceable STT, TTS, and LLM providers.
- Bind to localhost by default.
- Obtain approval before introducing external services.

## Documentation

- Keep `PLAN.md` focused on scope, decisions, and acceptance criteria.
- Keep `HANDOFF.md` focused on current state, blockers, and next steps.
- Update documents only when relevant information changes.
- Avoid duplicating information across documents.

## Completion Report

Report concisely.

1. Changes made.
2. Verification results.
3. Blockers or limitations.
4. Decisions and assumptions.
5. Recommended next action.

Stop when the requested task is complete.
