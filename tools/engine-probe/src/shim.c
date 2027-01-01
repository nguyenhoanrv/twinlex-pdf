/* MuPDF functions the `mupdf` crate does not reach. An error inside MuPDF jumps out with longjmp, which must not cross Rust: every function
   here catches it and returns a message, or NULL when it worked. Each opens its own context, so a failure cannot touch the caller's. */
#include <mupdf/fitz.h>
#include <mupdf/pdf.h>
#include <string.h>

static char message[256];

/* Keeps only the used glyphs of every font, like PyMuPDF's `subset_fonts(fallback=False)`, and saves. */
const char *probe_subset_fonts(const char *from, const char *to, int garbage, int subset, int object_streams)
{
	fz_context *ctx = fz_new_context(NULL, NULL, FZ_STORE_DEFAULT);
	pdf_document *doc = NULL;
	const char *failure = NULL;
	if (!ctx)
		return "no context";
	fz_var(doc);
	fz_try(ctx)
	{
		pdf_write_options options = pdf_default_write_options;
		fz_register_document_handlers(ctx);
		doc = pdf_open_document(ctx, from);
		if (subset)
			pdf_subset_fonts(ctx, doc, 0, NULL);
		options.do_garbage = garbage;
		options.do_compress = 1;
		options.do_compress_fonts = 1;
		options.do_compress_images = 1;
		options.do_use_objstms = object_streams;
		pdf_save_document(ctx, doc, to, &options);
	}
	fz_always(ctx)
		pdf_drop_document(ctx, doc);
	fz_catch(ctx)
	{
		strncpy(message, fz_caught_message(ctx), sizeof message - 1);
		fz_ignore_error(ctx);
		failure = message;
	}
	fz_drop_context(ctx);
	return failure;
}
