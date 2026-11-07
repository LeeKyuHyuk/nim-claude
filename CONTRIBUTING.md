# Contributing (Template Repository)

This guide applies to the upstream template repository only. Projects created from this template can delete or replace this file.

## Documentation Rules

- `README.md` (English) and its translations — `README-ko.md` (Korean), `README-zh.md` (Chinese), `README-ja.md` (Japanese) — must stay in 1:1 structural sync: same sections, same Getting Started commands, and an identical language-switcher block right after the title.
- Everything except the translated README files must be written in English (the language names in the switcher keep their native scripts).

## Formatting

All documents are formatted with Prettier. Check before committing:

```bash
npx prettier --check README*.md CLAUDE.md CONTRIBUTING.md
npx prettier --write README*.md CLAUDE.md CONTRIBUTING.md
```

## Verifying Changes

See the "Verifying the Hooks" section in [CLAUDE.md](CLAUDE.md) — including the critical gotcha about the live hook scanning your own test commands.
