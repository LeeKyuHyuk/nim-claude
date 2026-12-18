---
name: unit-test
description: Principles and patterns for writing Rust unit tests — regression, refactoring, feedback, maintainability. Adapted for Rust (cargo test) from the C++ unit-test skill.
category: testing
---

<!--
Source: https://raw.githubusercontent.com/LeeKyuHyuk/virt-rpi-wasm/refs/heads/master/.claude/skills/unit-test.md
(C++ / Google Test / CTest unit-test skill), adapted for Rust in this project.
Tooling mapping: Google Test TEST/TEST_F → built-in #[test] in #[cfg(test)]
modules; CTest → cargo test; GTEST_SKIP → #[ignore = "reason"]; fixtures →
setup helper functions/types inside the test module.
-->

**Use this skill when writing, reviewing, or refactoring Rust unit tests.** Apply these principles to keep tests reliable, fast, and maintainable.

## Core Elements of Unit Testing

Unit tests serve four interdependent purposes. Neglecting any one degrades the value of the suite.

| Element | What it means | What happens when neglected |
|---------|---------------|----------------------------|
| **Regression protection** | Tests encode known failure modes; when a bug is fixed, a test is added so it never returns. | Bugs reappear across code changes. |
| **Refactoring tolerance** | Tests validate external behavior, not internal structure. | Fear of changing code; dead tests that pass but verify nothing useful. |
| **Fast feedback** | Tests run in seconds (or minutes at most). Developers run them constantly. | Tests are skipped; bugs reach production. |
| **Maintainability** | Tests are as clean and well-organized as production code. | Test suites become unmaintainable; developers stop fixing broken tests. |

**Guidance for Claude Code:** When writing or reviewing a test, verify it serves at least two of the four elements. A test that protects against regression but breaks on harmless refactoring has traded one element for another — surface the trade-off.

## The AAA Pattern

Every unit test follows **Arrange → Act → Assert**. Structure each test as three distinct phases:

```
1. **Arrange** — Set up the preconditions: create values, initialize state, inject dependencies. Keep it minimal: only what the code under test actually needs.

2. **Act** — Execute the single behavior under test. One function call, one operation. Not two, not a workflow.

3. **Assert** — Verify the outcome. Check observable state, return values, or side effects. One assertion per concept under test (though related assertions about the same outcome are fine).
```

### Example (Rust built-in test harness)

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_to_max_length() {
        // Arrange
        let input = "hello world";
        let max_len = 5;

        // Act
        let result = truncate_to_max(input, max_len);

        // Assert
        assert_eq!(result, "hello");
    }
}
```

Assertions: use `assert_eq!` / `assert_ne!` for equality (they print both values on failure), `assert!` for boolean conditions, and `#[should_panic(expected = "...")]` for the rare case where panicking *is* the specified behavior — prefer `Result`-returning APIs and assert on the error instead.

### When to break AAA

If setting up preconditions is so verbose that it obscures what the test is testing, extract the setup into a helper function or a small fixture struct inside the same `#[cfg(test)]` module (Rust has no inherited fixture classes; composition replaces `FooTest : ::testing::Test`). Helpers handle arrangement; individual tests then only `Act` and `Assert`. Do not use helpers as a crutch for poorly organized tests — if a helper serves more than one unrelated test concept, split it.

## Writing Principles

### Test behavior, not implementation

Tests should verify what a system does, not how it does it. If refactoring the implementation (changing internal data structures, moving functions between modules, renaming private helpers) causes the test to break, the test is coupled to the implementation — extract the invariant behavior it was actually trying to verify and test that instead.

### Full isolation

Each test must be independent. No shared mutable state. No test depends on the order of execution. No test depends on another test having run first. If you delete all tests except one, the remaining test must still pass.

`cargo test` runs tests in parallel by default and in any order, so this is enforced by the harness — a flaky ordering-dependent test will fail intermittently, not reliably.

Practical isolation techniques:
- Create fresh values per test (not shared across tests; avoid `static`/`lazy` state, especially `static mut`, which is also `unsafe` and forbidden in this project)
- Use unique temp paths per test (`std::env::temp_dir()` + process/thread-unique names); never leave artifacts behind
- Inject dependencies via traits and generics (network, filesystem, time) so tests can pass test doubles
- Prefer passing dependencies as parameters over reaching for global state; if a test-only dependency crate such as `mockall` would help, ask for approval before adding it (see Prohibitions in CLAUDE.md)

### Test independence

This is a corollary of full isolation stated separately because it is so commonly violated. A test that passes only when another test runs first is a hidden dependency. Even if you cannot fully isolate the test (e.g., a file must exist before a test reads it), document the dependency explicitly and create a setup helper that establishes it.

### Simple naming

Test names should describe the scenario being tested, not the mechanism. A good test name reads as a sentence: `returns_404_for_unknown_path`. A bad name: `test_3` or `test_method`.

Naming convention for this project's tests:
- **Test functions** (`#[test]`): `snake_case`, describing the scenario — e.g., `truncates_to_max_length`, `falls_back_to_default_port`.
- **Test modules**: `tests`, marked `#[cfg(test)]` — e.g., `#[cfg(test)] mod tests` at the bottom of the module under test.
- **Integration test files**: `snake_case` in the `tests/` directory — e.g., `tests/server_basic.rs`.
- **Shared test helpers/fixtures**: `snake_case` functions or structs inside the test module.

## Anti-Patterns to Avoid

### Obsession with internal implementation

❌ Asserting on a private helper being called, verifying the exact internal container type, or asserting on an implementation-specific ordering.

✅ Check the externally observable result. If the behavior is correct but the internal structure changed, the test should still pass.

### Logic in test code

❌ Putting conditionals, loops, or complex setup logic inside tests. If you need to compute what the expected value is, that computation belongs in the production code (or a helper shared with production).

✅ Keep test logic flat: arrange inputs, act, compare with `assert_eq!`. If setup is complex, extract a helper or fixture struct.

Example — bad:
```rust
#[test]
fn processes_even_numbers() {
    // Anti-pattern: conditional logic in test
    let mut inputs = Vec::new();
    for i in 0..10 {
        if i % 2 == 0 {
            inputs.push(i);
        }
    }
    // ...
}
```

Example — good:
```rust
#[test]
fn processes_even_numbers() {
    // Arrange: simple, declarative
    let inputs = vec![0, 2, 4, 6, 8];

    // Act
    let result = process(inputs);

    // Assert
    assert_eq!(result.len(), 5);
}
```

### Excessive integration testing masked as unit testing

❌ Unit tests that start servers, open network connections, or exercise the full stack. They are slower, fragile, and make it hard to identify which component is broken.

✅ Unit tests test one unit (function, type, module) in isolation. Use a separate integration test suite for end-to-end scenarios.

**This project's test setup:** unit tests live inline in `#[cfg(test)] mod tests` blocks next to the code under test and run on the host via `cargo test`. This project compiles to WebAssembly — core logic must stay testable on the host (see the Architecture Principles in CLAUDE.md). Tests that must run in a browser/wasm environment (e.g., via `wasm-bindgen-test`) would be a separate suite and require a new dev-dependency with user approval; do not silently convert host unit tests into wasm tests.

## Reference: This Project's Test Setup

This project uses:
- **The built-in `cargo test` harness** (no external test framework is currently a dependency)
- **Inline unit tests**: `#[cfg(test)] mod tests` at the bottom of each module in `src/`
- **Integration tests** (if needed): standalone files in `tests/` at the crate root
- **Dual-target requirement**: the crate must keep compiling and passing for both the host and `wasm32-unknown-unknown` (see Build & Test Commands in CLAUDE.md)

When adding new tests:
1. Add a `#[cfg(test)] mod tests` block (or extend the existing one) at the bottom of the module under test
2. Add a `#[test]` function following AAA, with a scenario-describing `snake_case` name
3. Run `cargo test <name>` for the single test, then the full `cargo test`
4. Confirm `cargo clippy --all-targets -- -D warnings` still passes — test code follows the same strict rules (no `unwrap()`/`expect()`/`panic!` outside test assertions' natural use, no `unsafe`)

## Rules

- Every bug fix should include a test that would have caught the bug (or proven the fix works).
- Tests should run in under a few minutes total. If a test suite exceeds that, split into fast unit tests and slow integration tests.
- Test names are the most important documentation a test has. Write them as sentences describing scenarios.
- If a test needs to be skipped, use `#[ignore = "reason"]` — never comment it out or delete it. Skipped tests still compile, so they do not rot silently.
- When a production API changes in a way that breaks tests, evaluate: was the test testing behavior (keep and update) or implementation (rewrite)?
