# Implementation receipt — PMAT-2582 — the package name and version of store-import are data, not shell text

verdict: PASS for the change as written; the reviews are on the pull request.

## Identity

- ticket PMAT-2582 (forjar#2582); kind: code, security, low severity. In 1.39.0 too.
- `src/core/store/provider.rs`: `import_command` puts the reference and the version into the command as one quoted word. A name of plain characters gets no quotes, so its command is as before.
- `validate_import` refuses a reference or a version that begins with `-`: the provider would read it as an option, and quotes do not help against that. Control characters are refused too: the quoting leaves out all of them but the tab, so a `-` behind one would come first.

## Falsifier

- `a_hostile_name_or_version_reaches_the_provider_as_text`: six texts, all eight providers, run by bash with stand-ins for the providers. Red without the change.
- `a_name_or_version_like_an_option_is_refused`: red without the change.
- `a_control_character_cannot_hide_an_option`: a line break before the `-` is refused as well. Found by the review of this change.
- `an_ordinary_name_gets_no_quotes`: green before and after.
- The built program with a stand-in `uv`:

| Name | Second command before | after |
|---|---|---|
| `a;touch ran` | runs | does not run |
| `a$(touch ran)` | runs | does not run |

- The name `it's` was refused by the script check before; it now reaches the provider.

## Limits

- No real provider was run.
- Every name or version that relied on the shell reading it breaks: options (`store-import cargo "ripgrep --locked"`), several packages (`store-import uv "flask requests"`), quotes of its own (`"'flask>=2'"`), `~` and `$VAR`. One with a line break at its end is refused. None of this was documented.
- What a provider does with a name it is given is not changed: a name can still point to any package.
- The path of the temp folder is put between single quotes as before; a `TMPDIR` that holds a single quote is not handled.

IMPL-PMAT-2582-RECEIPT-END
