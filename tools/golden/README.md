# Documents for tests

`fixtures/*.pdf` are five small synthetic documents: `text` (two pages of text), `toc` (a contents page), `ja` (two pages in Japanese), `slides`
(two slides that are pictures) and `scan` (a page of text as a slightly tilted picture). The tests of the engine translate them, and the app shows them in its pictures.

The bytes are committed and were made once. Do not make them again: another version of the library would write other bytes, and every
recorded run would have to be looked at again.

What the engine must write for `text`, `toc` and `ja` is recorded in `packages/engine/tests/runs/golden/`; see
[Engine tests](../../docs/development.md#engine-tests).
