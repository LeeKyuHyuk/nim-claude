---
name: rust
description: >
  Entry point for all Rust work in this project. Use this skill whenever
  creating or modifying Rust source files, Cargo.toml, or anything Rust-related.
  It links the mandatory style guide and coding conventions that govern Rust
  code in this project.
---

<!--
Umbrella skill: this file is a linking hub only. The detailed rules live in the
linked documents below. Both are based on official Rust team documentation
(style guide: rust-lang/rust, main branch as of 2026-11-08; coding conventions:
rustc-dev-guide at commit 1f4bdd6) and adapted for this project.
-->

# Rust Skills

When doing any Rust work in this project, follow **both** of the documents
linked below. Read the relevant document before writing or modifying code.

## 1. Style guide (formatting)

- [style-guide/SKILL.md](style-guide/SKILL.md)

The default Rust style: formatting conventions (indentation, trailing commas,
comments, attributes, sorting), items, statements, expressions, types, and
`Cargo.toml` conventions. Enforced mechanically by `cargo fmt --all` and
`cargo clippy --all-targets -- -D warnings`.

Detailed chapters: [style-guide/items.md](style-guide/items.md),
[style-guide/statements.md](style-guide/statements.md),
[style-guide/expressions.md](style-guide/expressions.md),
[style-guide/types.md](style-guide/types.md),
[style-guide/cargo.md](style-guide/cargo.md).

## 2. Coding conventions (correctness & process)

- [coding-conventions.md](coding-conventions.md)

Beyond formatting: exhaustive matches, TODO/FIXME comments, avoiding
duplicated sources of truth, using types to enforce invariants, writing useful
comments, preserving behavior, working in small steps, dependency usage, and
how to structure commits/PRs for review.

## 3. Unit testing

- [../unit-test.md](../unit-test.md)

Principles and patterns for writing Rust unit tests with the built-in
`cargo test` harness: the AAA pattern, test behavior (not implementation),
full isolation, scenario-describing names, and anti-patterns to avoid.
