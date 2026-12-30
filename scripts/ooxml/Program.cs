// Check PowerPoint files, and the workbooks inside them, against the Office Open XML schemas and the
// rules Office adds to them: `dotnet run --project scripts/ooxml -- <file.pptx>...`. It prints each
// problem with its part and place, and fails when there is one.
using DocumentFormat.OpenXml;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Validation;

if (args.Length == 0)
{
    Console.Error.WriteLine("ooxml: name at least one .pptx file");
    return 2;
}

var failed = false;

// Office itself writes these two side by side for a label that takes its words from cells; the
// validator knows both but expects one of them alone.
bool IsLabelFromCells(ValidationErrorInfo problem) =>
    problem.Node?.ChildElements.Select(child => child.LocalName)
        .SequenceEqual(["dlblFieldTable", "showDataLabelsRange"]) == true;

void Check(string name, OpenXmlPackage package)
{
    var problems = new OpenXmlValidator(FileFormatVersions.Microsoft365).Validate(package)
        .Where(problem => !IsLabelFromCells(problem)).ToList();
    foreach (var problem in problems)
    {
        Console.Error.WriteLine($"{name}{problem.Part?.Uri} {problem.Path?.XPath}: {problem.Description}");
    }
    failed |= problems.Count > 0;
}

foreach (var path in args)
{
    using var deck = PresentationDocument.Open(path, false);
    Check(path, deck);
    var charts = deck.PresentationPart!.SlideParts.SelectMany(slide => slide.ChartParts);
    var books = charts.Select(chart => chart.EmbeddedPackagePart).OfType<EmbeddedPackagePart>().ToList();
    foreach (var book in books)
    {
        using var stream = new MemoryStream();
        using (var data = book.GetStream()) data.CopyTo(stream);
        stream.Position = 0;
        using var workbook = SpreadsheetDocument.Open(stream, false);
        Check($"{path}{book.Uri}", workbook);
    }
    Console.WriteLine($"ooxml: {path}, {deck.PresentationPart.SlideParts.Count()} slides and {books.Count} workbooks checked");
}

return failed ? 1 : 0;
