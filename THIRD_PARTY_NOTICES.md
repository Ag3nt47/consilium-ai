# Third-party notices

## UI Design Bundle (Palamedes design tokens)

The color values, radii and type choices of Consilium's **Cyber**, **Slate** and **CRT** themes are adapted from the Palamedes design tokens in [Ag3nt47/UI-Design-Bundle](https://github.com/Ag3nt47/UI-Design-Bundle) (`projects/palamedes/design-tokens.json`). Only design values were used; no code or media was copied.

```
MIT License
Copyright (c) 2026 Ag3nt47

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

## GitHub mark (Octicons)

The update emblem (`src/updateemblem.tsx`) draws the GitHub mark with the path from GitHub's [Octicons](https://github.com/primer/octicons) icon set (`mark-github-16`), which is MIT licensed, Copyright (c) GitHub Inc.; the license text is the MIT text above. The mark itself is a GitHub trademark. Consilium shows it only to say that it is checking GitHub for a release or downloading one from there.

## Package dependencies

React, Vite, Tauri and the Rust crates listed in `package.json` and `src-tauri/Cargo.toml` keep their own licenses (MIT, Apache-2.0 or both). Their license texts are included with the packages.

The offline JavaScript and TypeScript outline worker includes Microsoft's TypeScript compiler,
licensed under Apache 2.0. The distributed frontend includes the compiler's license and
third-party notices in its `licenses` directory.

## SwitchBlade

The routing and exact calculation modules in src-tauri/src/super_harness are from
[SwitchBlade core 0.3.0](https://github.com/Ag3nt47/Local-A.I.-Super-Harness/tree/e69b3a480ac16daffae53b9be6dfb41cc3611832/src).
Copyright (c) 2026 Local A.I. Super Harness contributors. [MIT license](src-tauri/src/super_harness/LICENSE).


The SwitchBlade Python guest uses [Monty 1.7.0](https://github.com/pydantic/monty)
inside Wasmi. The [guest source, dependency lock and rebuild instructions](https://github.com/Ag3nt47/Local-A.I.-Super-Harness/tree/e69b3a480ac16daffae53b9be6dfb41cc3611832/python-vm)
are available at the pinned revision. See the [Monty license](public/licenses/switchblade/MONTY-LICENSE)
and the [notice](public/licenses/switchblade/PYTHON-NOTICE) and [license](public/licenses/switchblade/PYTHON-LICENSE)
for included CPython modules.

The JavaScript and SQLite guests embed [QuickJS 2025-09-13-2](public/licenses/switchblade/QUICKJS-LICENSE)
and [SQLite 3.51.2](public/licenses/switchblade/SQLITE-NOTICE) in WebAssembly.
See the [guest sources, hashes and rebuild instructions](https://github.com/Ag3nt47/Local-A.I.-Super-Harness/tree/e69b3a480ac16daffae53b9be6dfb41cc3611832/code-vm).
