//! Showing parts of a page of one document on a page of another one.

use std::fmt::Write as _;

use mupdf::pdf::{PdfDocument, PdfObject, PdfPage};
use mupdf::{Buffer, Rect};

use super::page_swap::append;

/// The name of the shown page in the resources of the page it is shown on.
const NAME: &str = "twSource";

fn whole_contents(page: &PdfObject) -> Result<Vec<u8>, mupdf::Error> {
    let Some(contents) = page.get_dict("Contents")? else { return Ok(Vec::new()) };
    if !contents.is_array()? {
        return contents.read_stream();
    }
    let mut all = Vec::new();
    for part in contents.array_iter()? {
        all.extend(part?.read_stream()?);
        all.push(b'\n'); // one operator never runs over two parts
    }
    Ok(all)
}

fn numbers(document: &PdfDocument, rect: &Rect) -> Result<PdfObject, mupdf::Error> {
    let mut array = document.new_array()?;
    for value in [rect.x0, rect.y0, rect.x1, rect.y1] {
        array.array_push(PdfObject::new_real(value)?)?;
    }
    Ok(array)
}

/// Shows page `donor_page` of `donor` over `page` of `document`, in the same place, but only what lies in `parts`. It is drawn once, through
/// one clip made of every part: a copy for each part would run the whole page each time.
pub fn show_parts(
    document: &mut PdfDocument,
    page: &mut PdfPage,
    donor: &PdfDocument,
    donor_page: usize,
    parts: &[Rect],
) -> Result<(), mupdf::Error> {
    let origin = donor.load_pdf_page(donor_page as i32)?;
    let to_page = origin.ctm()?;
    let (Some(from_page), Some(to_contents)) = (to_page.invert(), page.ctm()?.invert()) else { return Ok(()) };

    append(document, donor, donor_page)?;
    let last = document.page_count()? - 1;
    let copy = document.find_page(last)?;
    let mut form = document.new_dict()?;
    form.dict_put("Type", PdfObject::new_name("XObject")?)?;
    form.dict_put("Subtype", PdfObject::new_name("Form")?)?;
    form.dict_put("BBox", numbers(document, &origin.bounds()?.transform(&from_page))?)?;
    if let Some(resources) = copy.get_dict_inheritable("Resources")? {
        form.dict_put("Resources", resources)?;
    }
    let form = document.add_stream(&Buffer::from_bytes(&whole_contents(&copy)?)?, Some(&form), false)?;
    document.delete_page(last)?;

    let mut resources = page.resources()?;
    let mut shown = match resources.get_dict("XObject")? {
        Some(known) if known.is_dict()? => known.copy_dict()?, // it may belong to other pages too
        _ => document.new_dict()?,
    };
    let mut name = NAME.to_owned();
    while shown.get_dict(&name[..])?.is_some() {
        name.push('x');
    }
    shown.dict_put(&name[..], form)?;
    resources.dict_put("XObject", shown)?;

    let mut operators = String::from("Q\nq\n");
    for part in parts {
        let Rect { x0, y0, x1, y1 } = part.transform(&to_contents);
        writeln!(operators, "{x0:.3} {y0:.3} {:.3} {:.3} re", x1 - x0, y1 - y0).expect("text grows without errors");
    }
    let place = to_page * &to_contents;
    writeln!(operators, "W n {:.5} {:.5} {:.5} {:.5} {:.4} {:.4} cm /{name} Do Q", place.a, place.b, place.c, place.d, place.e, place.f)
        .expect("text grows without errors");
    page.insert_contents(document, b"q\n", false)?;
    page.insert_contents(document, operators.as_bytes(), true)?;
    Ok(())
}
