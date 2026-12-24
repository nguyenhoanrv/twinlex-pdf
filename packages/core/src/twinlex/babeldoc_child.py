"""Entry point of the child process in which pdf2zh_next runs BabelDOC.

The changes to BabelDOC (fonts, layout model, data of the paragraph map) are registered when `twinlex` is imported, and must be in place in
the child before it loads BabelDOC. A spawned child finds its target function by module name first, so a target that lives in `twinlex`
guarantees that, whatever program called the pipeline.
"""


def translate(*args) -> None:
    from pdf2zh_next.high_level import _translate_wrapper  # the child's own copy of the module: not replaced there

    _translate_wrapper(*args)


def install() -> None:
    """Makes pdf2zh_next start its child with `translate`. Call it only in the parent process."""
    from pdf2zh_next import high_level

    high_level._translate_wrapper = translate
