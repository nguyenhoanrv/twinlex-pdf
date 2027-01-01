"""Translation memory and user edits (overrides.json, glossary-user.csv) for the run."""

import dataclasses

from ... import edits
from ...memory import TranslationMemory
from ..context import MEMORY_FILE, MEMORY_TMP, RunContext


def run(ctx: RunContext) -> dict[str, str]:
    """Loads the translation memory (`ctx.memory`), applies the user's terms over `ctx.glossary`; returns the accepted paragraph edits."""
    assert ctx.glossary is not None
    log, out_dir, result, settings = ctx.progress.log, ctx.out_dir, ctx.result, ctx.settings
    # user edits (overrides.json, glossary-user.csv) are applied on every run
    memory_final = out_dir / MEMORY_FILE
    memory = TranslationMemory(memory_final, source_lang=ctx.opts.source_lang)
    has_overrides = bool(edits.load_overrides(out_dir)[0])
    # BabelDOC's cache is keyed by the prompt, so it cannot see edits: when there are edits, skip it and use the translation memory (same
    # model) in its place. With a different model the memory is unusable (like the cache), the paragraphs are retranslated with the new
    # model and the edits are still applied.
    bypass = has_overrides and not ctx.opts.ignore_cache and not ctx.opts.replay_memory
    if bypass:
        ctx.opts = dataclasses.replace(ctx.opts, bypass_cache=True)
    opts = ctx.opts
    use_memory = opts.replay_memory or bypass
    if opts.replay_memory:
        memory.load()
    elif bypass:
        memory.load(expect_model=settings.model)
    if not opts.replay_memory or opts.appending:
        memory.model = settings.model  # appending: the file's model is the latest append's model (`segments` records each part's)
        memory.glossary_sha256 = None  # made with the table of this run from here on
    memory.path = (
        out_dir / MEMORY_TMP
    )  # written to a temp file as it goes; renamed to translations.json only on success (cancel or failure leaves the old memory intact)
    user_terms = edits.load_user_glossary(out_dir)
    changed = (
        [] if opts.appending else edits.changed_terms(user_terms, edits.load_applied(out_dir))
    )  # appending does not rebuild old pages, so it does not consume all pending edits
    if changed and use_memory:
        dropped = memory.drop_matching(changed)
        result.glossary_terms_changed = changed
        log(f"== Thuật ngữ đã sửa ({len(changed)}): bỏ {dropped} đoạn khỏi bộ nhớ dịch, các đoạn đó sẽ được dịch lại")
    if user_terms:
        effective = out_dir / f"{ctx.name}.glossary.effective.csv"
        edits.merge_glossary(ctx.glossary, user_terms, effective)
        result.glossary_effective = str(effective)
        ctx.glossary = effective
    overrides, rejected = edits.load_overrides(out_dir, memory.sources() if use_memory else None)
    if rejected:
        result.override_rejected = rejected
        for r in rejected:
            log(f"   bỏ qua bản sửa của đoạn {r['id']}: {r['reason']}")
    ctx.memory, ctx.user_terms, ctx.use_memory, ctx.overrides = memory, user_terms, use_memory, overrides
    return overrides
