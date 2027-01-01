"""Make a PDF with what the sample documents lack: text under opaque shapes and pictures, invisible text, all on level and on turned pages, an outline and ligatures.

cases.py OUT.pdf FONT.ttf
"""

import sys

import pymupdf

TEXT = (
    "The office of the first official is open from nine to five. Visitors leave their offers at the front desk, and the staff files every "
    "one of them before the end of the day. "
)
HIDDEN = "This sentence lies under a shape and nobody can read it on the page."


def page(doc: pymupdf.Document, rotation: int, font: str) -> None:
    made = doc.new_page(width=400, height=560)
    made.insert_font("F0", fontfile=font)
    made.insert_textbox((40, 40, 360, 150), TEXT, fontname="F0", fontsize=11)
    made.insert_text((40, 180), HIDDEN, fontname="helv", fontsize=9)
    made.draw_rect((35, 168, 365, 188), color=None, fill=(0.2, 0.4, 0.8))
    made.insert_text((40, 220), HIDDEN, fontname="helv", fontsize=9)
    picture = pymupdf.Pixmap(pymupdf.csRGB, (0, 0, 40, 10), False)
    picture.set_rect(picture.irect, (230, 200, 90))
    made.insert_image((35, 208, 365, 228), pixmap=picture, keep_proportion=False)
    made.insert_text((40, 260), HIDDEN, fontname="helv", fontsize=9)
    made.draw_rect((35, 248, 200, 268), color=None, fill=(1, 1, 1))
    made.insert_text((40, 300), "This line has a shape behind it, not over it.", fontname="helv", fontsize=9)
    made.draw_rect((35, 288, 365, 308), color=None, fill=(0.9, 0.9, 0.9), overlay=False)
    made.insert_textbox((40, 340, 360, 480), TEXT * 2, fontname="helv", fontsize=10)
    made.insert_text((40, 500), "Old words that were corrected, nobody sees them.", fontname="helv", fontsize=10)
    made.draw_rect((35, 488, 365, 506), color=None, fill=(1, 1, 1))
    made.insert_text((41, 500), "New words in their place, everybody reads these.", fontname="helv", fontsize=10)
    made.insert_image((35, 515, 365, 545), pixmap=picture, keep_proportion=False)
    made.insert_text((40, 535), "Words of a text layer that lie on a picture.", fontname="helv", fontsize=10, render_mode=3)
    made.set_rotation(rotation)


def main() -> None:
    doc = pymupdf.open()
    for rotation in (0, 90, 180, 270):
        page(doc, rotation, sys.argv[2])
    doc.set_toc([[1, "Level", 1], [2, "Turned", 2], [3, "Upside down", 3], [1, "Turned the other way", 4]])
    doc.save(sys.argv[1], garbage=3, deflate=True)


if __name__ == "__main__":
    main()
