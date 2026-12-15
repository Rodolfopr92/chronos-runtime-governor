#!/usr/bin/env python3
"""Generate conventional OOXML from independent applications and verify the inventory."""
import importlib.metadata
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from docx import Document
from pptx import Presentation
import xlsxwriter

ROOT = Path(__file__).resolve().parents[1]


def main():
    for package in ("python-docx", "XlsxWriter", "python-pptx"):
        print(f"{package} {importlib.metadata.version(package)}", flush=True)
    with TemporaryDirectory(prefix="chronos-office-compat-") as path:
        out = Path(path)
        word = Document()
        word.add_paragraph("CHRONOS synthetic office fixture")
        word.add_table(rows=2, cols=2).cell(0, 0).text = "Inventory only"
        word.save(out / "word.docx")

        with xlsxwriter.Workbook(out / "sheet.xlsx") as workbook:
            sheet = workbook.add_worksheet("Inventory")
            sheet.write_row(0, 0, ("Widget", 4))
            sheet.write_formula(1, 1, "=B1*2", None, 8)

        deck = Presentation()
        slide = deck.slides.add_slide(deck.slide_layouts[0])
        slide.shapes.title.text = "CHRONOS synthetic office fixture"
        deck.save(out / "deck.pptx")

        with (out / "expected.tsv").open("w", encoding="ascii") as listing:
            for kind, file, principal in (
                ("docx", "word.docx", "word/document.xml"),
                ("xlsx", "sheet.xlsx", "xl/workbook.xml"),
                ("pptx", "deck.pptx", "ppt/presentation.xml"),
            ):
                with ZipFile(out / file) as archive:
                    assert archive.testzip() is None
                    assert principal in archive.namelist()
                    entries = archive.infolist()
                    expanded = sum(len(archive.read(entry)) for entry in entries)
                listing.write(f"{kind}\t{file}\t{(out / file).stat().st_size}\t{len(entries)}\t{expanded}\n")
        subprocess.run(
            ["cargo", "test", "--locked", "--manifest-path", str(ROOT / "integrations/office/Cargo.toml"),
             "--test", "generator_compat", "--", "--ignored", "--nocapture"],
            cwd=ROOT,
            env={**os.environ, "CHRONOS_OFFICE_COMPAT_FIXTURES": str(out)},
            check=True,
        )


if __name__ == "__main__":
    main()
