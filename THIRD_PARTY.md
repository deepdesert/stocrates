# What comes from others

Stocrates is under the MIT License (see `LICENSE`). These parts come from other
projects and stay under their own.

## orca-bots

The wording of the short skill files that Stocrates writes for Claude Code and
Codex is adapted from [orca-bots](https://github.com/secondshift-labs/orca-bots).
It is in `crates/ai/src/outside/plugin.rs`. The way a skill sends an agent to a
command for its guide is theirs as well.

```text
MIT License

Copyright (c) 2026 Erik Saulnier

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Orca

The page of AI accounts and the bar that says how much of each plan is used follow
the example of [Orca](https://github.com/stablyai/orca). None of its code is here.

## Packages

The Rust packages that Stocrates is built with are listed in `Cargo.lock`. Each
carries its own license. In a released app the About window shows them all.
