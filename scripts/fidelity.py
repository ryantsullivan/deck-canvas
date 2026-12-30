#!/usr/bin/env python3
"""Check a written .pptx the way other tools will read it.

    fidelity.py <file.pptx> <expect.json> <work dir>

Every XML part must be well formed (xmllint), python-pptx must open the file and find the slides,
charts and notes the expectations name, every embedded workbook must open in openpyxl, and
LibreOffice must convert it to a PDF with one page per slide. The PDF and a PNG of each page are
left in the work dir for a look.
"""

import json
import pathlib
import subprocess
import sys
import zipfile

import openpyxl
from pptx import Presentation
from pptx.enum.shapes import MSO_SHAPE_TYPE


def fail(message):
    print(f"fidelity: {message}", file=sys.stderr)
    sys.exit(1)


def walk(shapes):
    """Every shape, inside groups too."""
    for shape in shapes:
        yield shape
        if shape.shape_type == MSO_SHAPE_TYPE.GROUP:
            yield from walk(shape.shapes)


def check_formulas(book, work):
    """The value kept beside each formula is the one LibreOffice works out."""
    formulas = openpyxl.load_workbook(book)
    if not any(cell.data_type == "f" for row in formulas.active.iter_rows() for cell in row):
        return
    kept = openpyxl.load_workbook(book, data_only=True).active
    # Saving drops the kept values, so they have to be worked out again.
    bare = work / f"{book.stem}-bare.xlsx"
    formulas.save(bare)
    subprocess.run(
        ["soffice", "--headless", "--convert-to", "ods", "--outdir", str(work), str(bare)],
        check=True,
        capture_output=True,
        timeout=300,
    )
    subprocess.run(
        ["soffice", "--headless", "--convert-to", "xlsx:Calc MS Excel 2007 XML", "--outdir", str(work / "again"), str(bare.with_suffix(".ods"))],
        check=True,
        capture_output=True,
        timeout=300,
    )
    again = openpyxl.load_workbook(work / "again" / bare.name, data_only=True).active
    for row in formulas.active.iter_rows():
        for cell in row:
            if cell.data_type != "f":
                continue
            want, got = again[cell.coordinate].value, kept[cell.coordinate].value
            # Empty words read back as no value at all.
            numbers = isinstance(want, (int, float)) and isinstance(got, (int, float))
            same = abs(want - got) < 1e-6 if numbers else (want or "") == (got or "")
            if not same:
                fail(f"{book.name} {cell.coordinate}: keeps {got}, but {cell.value} gives {want}")


def main():
    if len(sys.argv) != 4:
        fail(__doc__.strip().splitlines()[2].strip())
    pptx_path, expect_path, work = map(pathlib.Path, sys.argv[1:])
    expect = json.loads(expect_path.read_text())
    work.mkdir(parents=True, exist_ok=True)

    with zipfile.ZipFile(pptx_path) as package:
        bad = package.testzip()
        if bad:
            fail(f"{bad} is damaged in the package")
        names = package.namelist()
        if names[0] != "[Content_Types].xml":
            fail("[Content_Types].xml is not the first part")
        parts = work / "parts"
        package.extractall(parts)
    xml_parts = [str(parts / n) for n in names if n.endswith((".xml", ".rels"))]
    result = subprocess.run(["xmllint", "--noout", *xml_parts], capture_output=True, text=True)
    if result.returncode != 0:
        fail(f"xmllint found badly formed XML:\n{result.stderr}")
    books = [n for n in names if n.endswith(".xlsx")]
    for book in books:
        sheet = openpyxl.load_workbook(parts / book).active
        if sheet.max_row < 2 or sheet.max_column < 2:
            fail(f"{book} holds no data")
        check_formulas(parts / book, work)

    deck = Presentation(str(pptx_path))
    if len(deck.slides) != expect["slides"]:
        fail(f"python-pptx sees {len(deck.slides)} slides, expected {expect['slides']}")
    charts = []
    for n, slide in enumerate(deck.slides, start=1):
        for shape in walk(slide.shapes):
            if getattr(shape, "has_chart", False):
                chart = shape.chart
                charts.append(str(chart.chart_type).split(" ")[0].split(".")[-1])
                for plot in chart.plots:
                    for series in plot.series:
                        values = [v for v in series.values if v is not None]
                        if not values:
                            fail(f"slide {n}: series {series.name!r} has no values")
        want = expect.get("notes", {}).get(str(n))
        if want is not None:
            text = slide.notes_slide.notes_text_frame.text if slide.has_notes_slide else ""
            if want not in text:
                fail(f"slide {n}: notes {text!r} do not hold {want!r}")
        shapes = list(walk(slide.shapes))
        for want in expect.get("text", {}).get(str(n), []):
            text = " ".join(s.text_frame.text for s in shapes if s.has_text_frame)
            if want not in text:
                fail(f"slide {n}: no text holds {want!r}")
        groups = [s.name for s in shapes if s.shape_type == MSO_SHAPE_TYPE.GROUP]
        for want in expect.get("groups", {}).get(str(n), []):
            if want not in groups:
                fail(f"slide {n}: no group is named {want!r} (groups: {groups})")
        tables = [s.table for s in shapes if getattr(s, "has_table", False)]
        want = expect.get("tables", {}).get(str(n))
        if want is not None and [[len(t.rows), len(t.columns)] for t in tables] != [want]:
            fail(f"slide {n}: expected one native table of {want[0]} rows and {want[1]} columns")
        want = expect.get("joined", {}).get(str(n))
        if want is not None:
            ids = {s.shape_id for s in shapes}
            joins = [s._element.nvCxnSpPr.cNvCxnSpPr for s in shapes if s._element.tag.endswith("}cxnSp")]
            joined = [j for j in joins if j.stCxn is not None and j.endCxn is not None]
            if len(joined) != want or not all({j.stCxn.id, j.endCxn.id} <= ids for j in joined):
                fail(f"slide {n}: {len(joined)} connectors join two shapes, expected {want}")
        want = expect.get("pictures", {}).get(str(n))
        if want is not None:
            pictures = [s for s in shapes if s.shape_type == MSO_SHAPE_TYPE.PICTURE]
            described = [s for s in pictures if s._element.nvPicPr.cNvPr.get("descr") and s.image.blob]
            if [s.name for s in described] != want:
                fail(f"slide {n}: expected the pictures {want} with their descriptions")
        for name in expect.get("drawn", {}).get(str(n), []):
            if not any(s.name == name and s._element.find(".//{*}custGeom") is not None for s in shapes):
                fail(f"slide {n}: `{name}` is not a native shape")
    if charts != expect["charts"]:
        fail(f"python-pptx sees charts {charts}, expected {expect['charts']}")
    if len(books) != len(charts):
        fail(f"{len(charts)} charts but {len(books)} embedded workbooks")

    subprocess.run(
        ["soffice", "--headless", "--convert-to", "pdf", "--outdir", str(work), str(pptx_path)],
        check=True,
        capture_output=True,
        timeout=300,
    )
    pdf = work / (pptx_path.stem + ".pdf")
    info = subprocess.run(["pdfinfo", str(pdf)], check=True, capture_output=True, text=True).stdout
    pages = next(int(line.split()[-1]) for line in info.splitlines() if line.startswith("Pages:"))
    if pages != expect["slides"]:
        fail(f"LibreOffice made {pages} pages, expected {expect['slides']}")
    subprocess.run(["pdftoppm", "-png", "-r", "60", str(pdf), str(work / "page")], check=True)
    check_own_pdf(pptx_path.with_suffix(".pdf"), expect)
    print(f"fidelity: {pptx_path.name} ok: {pages} slides, charts {charts}, {len(books)} workbooks")


def check_own_pdf(pdf, expect):
    """Our own PDF: one page per slide, the pack's font embedded, and the text still text."""
    if not pdf.exists():
        fail(f"{pdf} was not written beside the pptx")
    info = subprocess.run(["pdfinfo", str(pdf)], check=True, capture_output=True, text=True).stdout
    pages = next(int(line.split()[-1]) for line in info.splitlines() if line.startswith("Pages:"))
    if pages != expect["slides"]:
        fail(f"our PDF has {pages} pages, expected {expect['slides']}")
    fonts = subprocess.run(["pdffonts", str(pdf)], check=True, capture_output=True, text=True).stdout
    rows = [line.split() for line in fonts.splitlines()[2:]]
    if not rows or not all("Inter" in row[0] and row[-5] == "yes" for row in rows):
        fail(f"every font in our PDF should be an embedded Inter subset:\n{fonts}")
    for n, wanted in expect.get("text", {}).items():
        text = subprocess.run(
            ["pdftotext", "-f", n, "-l", n, "-layout", str(pdf), "-"],
            check=True,
            capture_output=True,
            text=True,
        ).stdout
        flat = " ".join(text.split())
        for want in wanted:
            if want not in flat:
                fail(f"page {n} of our PDF should say {want!r}; it says {flat[:300]!r}")


if __name__ == "__main__":
    main()
