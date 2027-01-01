//! Typeset pages as the writer takes them. Copied from `py_bridge/src/pipeline_runner.rs` of BabelDOC 0.8.2 (AGPL-3.0), which has no Python in it.

use babeldoc_ir::{TypesettingIrDocument, TypesettingParagraphContent, WriterCharacterPayload, WriterIrDocument, WriterIrPage, WriterParagraphContent};

pub fn typesetting_into_writer(mut doc: TypesettingIrDocument) -> WriterIrDocument {
    let pages: Vec<WriterIrPage> = std::mem::take(doc.pages_mut())
        .into_iter()
        .map(|mut page| {
            let xobjects = page
                .xobjects()
                .iter()
                .cloned()
                .map(|x| x.into_writer())
                .collect();
            let layouts = page
                .layouts()
                .iter()
                .cloned()
                .map(|l| l.into_writer())
                .collect();
            let rects = std::mem::take(page.debug_rectangles_mut())
                .into_iter()
                .map(|r| r.into_writer())
                .collect();
            let labels = std::mem::take(page.debug_labels_mut())
                .into_iter()
                .map(|mut label| {
                    let rendered = std::mem::take(label.rendered_characters_mut())
                        .into_iter()
                        .map(|c| {
                            let payload: WriterCharacterPayload = c.payload().clone().into_writer();
                            c.into_writer(payload)
                        })
                        .collect();
                    label.into_writer(rendered)
                })
                .collect();
            let paragraphs = std::mem::take(page.paragraphs_mut())
                .into_iter()
                .map(|mut para| {
                    let content = std::mem::take(para.content_mut())
                        .into_iter()
                        .map(|item| match item {
                            TypesettingParagraphContent::Formula { id } => {
                                WriterParagraphContent::Formula { id }
                            }
                            TypesettingParagraphContent::RenderedCharacter { value } => {
                                let payload = value.payload().clone().into_writer();
                                WriterParagraphContent::RenderedCharacter {
                                    value: value.into_writer(payload),
                                }
                            }
                        })
                        .collect();
                    para.into_writer(content)
                })
                .collect();
            let chars = page
                .ungrouped_characters()
                .iter()
                .cloned()
                .map(|c| {
                    let payload = c.payload().clone().into_writer();
                    c.into_writer(payload)
                })
                .collect();
            let curves = std::mem::take(page.curves_mut())
                .into_iter()
                .map(|c| c.into_writer())
                .collect();
            let forms = std::mem::take(page.forms_mut())
                .into_iter()
                .map(|f| f.into_writer())
                .collect();
            page.into_writer(
                xobjects,
                layouts,
                rects,
                labels,
                paragraphs,
                chars,
                curves,
                forms,
            )
        })
        .collect();
    doc.into_writer(pages)
}
