# About this fork

This is **Benchpress**, a modified version of [Zed](https://github.com/zed-industries/zed) for Frappe development. It is not made, sponsored or endorsed by Zed Industries. "Zed" and its logo are their trademarks.

Modified since 2026-12-27. The main changes:

- `crates/github_issues_panel`: a dock panel with the repository's GitHub issues
- Name, bundle id, icon, binary name and data folders of the `dev` release channel
- No takeover of `zed://` links, of the `zed` command or of Zed's uninstaller

`git diff main...dev` shows every change; `main` is an unmodified copy of upstream.

## License

The same as Zed's: GPL-3.0-or-later ([LICENSE-GPL](LICENSE-GPL)), with parts under Apache-2.0 ([LICENSE-APACHE](LICENSE-APACHE)) as marked in each crate. Our changes are under the license of the crate they are in, and new crates under GPL-3.0-or-later. Anyone who receives a build must be able to get its source code.
