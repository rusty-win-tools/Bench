using System.Text;
using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record Transform(string Name, string Ext, int Bytes, string Preview, bool Truncated, bool Copy);
    private sealed record Analysis(long Revision, string Kind, string Summary, string[] Headers, string[][] Rows, bool Limited, Transform[] Outputs);

    private static readonly (string Name, string Glyph, string Help)[] Formats =
    [
        ("Auto-detect", "\uE721", "Recognize structured data offline. Choose a format in the sidebar to override the guess."),
        ("JSON", "\uE943", "Inspect JSON Pointers and types. Formatting preserves number tokens, key order and string escapes."),
        ("CSV", "\uE80A", "Every row is data. Check formulas before opening untrusted CSV in a spreadsheet."),
        ("URL & query", "\uE71B", "Inspect a URL or query without fetching it. Remove credentials before pasting."),
        ("Percent coding", "\uE8AB", "Decode one UTF-8 layer, or encode a literal component. Form style treats + as a space."),
        ("Timestamp", "\uE823", "Convert UTC, Unix seconds and milliseconds. For ambiguous numbers, choose the input unit."),
        ("Plain text", "\uE8A5", "Count words, characters and line endings. Format normalizes CR and CRLF to LF.")
    ];
    private static readonly JsonSerializerOptions AnalysisJson = new(JsonSerializerDefaults.Web);
    private readonly DispatcherTimer debounce = new() { Interval = TimeSpan.FromMilliseconds(280) };
    private readonly ComboBox units = new() { Header = "Input time", MinWidth = 154 };
    private readonly ComboBox encoding = new() { Header = "Input encoding", MinWidth = 154 };
    private readonly CheckBox form = new() { Content = "Form style", VerticalAlignment = VerticalAlignment.Bottom };
    private readonly TextBlock formatHint = new() { TextWrapping = TextWrapping.Wrap };
    private readonly TextBlock sizeHint = Caption("");
    private readonly ContentControl editorHost = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly ContentControl inspector = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly ScrollViewer surface = new();
    private Grid? activePage;
    private string input = "", selectedView = "Preview", exportName = "Bench";
    private long generation;
    private int mode;
    private bool exporting, opening, awaitingReview;

    private void BuildPages()
    {
        ReceivePathsAsync = ReviewBenchAsync;
        InstallBenchDrop();
        CanClosePreviewAsync = async () =>
        {
            if (exporting || opening) { Notify("Wait for the file operation to finish before closing."); return false; }
            return input.Length == 0 || await ConfirmAsync("Discard this workspace?",
                "Input and results are kept in memory only. Exported files and the clipboard will not change.", "Discard");
        };
        var open = ActionButton("Open file…", OpenBenchAsync);
        var analyze = ActionButton("Analyze", AnalyzeAsync, true);
        var clear = ActionButton("Clear", async () =>
        {
            if (input.Length == 0 || !await ConfirmAsync("Clear this workspace?", "Discard the input, results and editor undo history? Exported files and the clipboard are unchanged.", "Clear")) return;
            ReplaceInput("");
            await CallAsync(new { op = "clear" });
        });
        Shortcut(open, VirtualKey.O);
        Shortcut(analyze, VirtualKey.Enter);
        var left = new StackPanel { Spacing = 12 };
        left.Children.Add(Row(Heading("Input"), new Grid(), open));
        left.Children.Add(formatHint);
        left.Children.Add(new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { units, encoding, form } });
        left.Children.Add(editorHost);
        left.Children.Add(sizeHint);
        left.Children.Add(new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { analyze, clear } });
        var split = new Grid { ColumnSpacing = 14, Margin = new(0, 0, 10, 12) };
        split.ColumnDefinitions.Add(new() { Width = new GridLength(4, GridUnitType.Star), MinWidth = 300 });
        split.ColumnDefinitions.Add(new() { Width = new GridLength(6, GridUnitType.Star) });
        split.Children.Add(Card(left));
        var right = Card(inspector);
        Grid.SetColumn(right, 1);
        split.Children.Add(right);
        surface.Content = split;
        debounce.Tick += async (_, _) => await GuardAsync(AnalyzeAsync);
        ReplaceInput("");
        for (int i = 0; i < Formats.Length; i++)
        {
            int kind = i;
            var panel = new Grid();
            AddPage(Formats[i].Name, Formats[i].Glyph, panel, async () =>
            {
                if (activePage != panel)
                {
                    activePage?.Children.Remove(surface);
                    panel.Children.Add(surface);
                    activePage = panel;
                }
                mode = kind;
                formatHint.Text = Formats[kind].Help;
                units.Visibility = ShowIf(kind == 5);
                encoding.Visibility = form.Visibility = ShowIf(kind == 4);
                InvalidateAnalysis();
                if (units.ItemsSource == null)
                {
                    var options = await CallAsync(new { op = "options" });
                    if (activePage != panel) return;
                    units.ItemsSource = options.GetProperty("units").Deserialize<string[]>();
                    encoding.ItemsSource = options.GetProperty("encodings").Deserialize<string[]>();
                    units.SelectedIndex = encoding.SelectedIndex = 0;
                    units.SelectionChanged += (_, _) => InvalidateAnalysis();
                    encoding.SelectionChanged += (_, _) => InvalidateAnalysis();
                    form.Click += (_, _) => InvalidateAnalysis();
                }
                if (!awaitingReview) await AnalyzeAsync();
            });
        }
    }

    private static void Shortcut(Button button, VirtualKey key, bool shift = false)
    {
        button.KeyboardAccelerators.Add(new KeyboardAccelerator
        {
            Key = key,
            Modifiers = shift ? VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift : VirtualKeyModifiers.Control
        });
    }

    private async Task OpenBenchAsync()
    {
        if (!opening && !exporting && await OpenFileAsync() is string path) await ReviewBenchAsync([path]);
    }

    private void InstallBenchDrop()
    {
        Root.AllowDrop = true;
        Root.DragOver += (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            args.AcceptedOperation = opening || exporting || hostDialog ? DataPackageOperation.None : DataPackageOperation.Copy;
            args.Handled = true;
        };
        Root.Drop += async (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            args.Handled = true;
            if (opening || exporting || hostDialog) return;
            string[]? paths = null;
            var deferral = args.GetDeferral();
            try
            {
                await GuardAsync(async () =>
                {
                    var items = await args.DataView.GetStorageItemsAsync();
                    if (items.Count != 1) throw new ArgumentException("Drop one UTF-8 file at a time.");
                    paths = items.Select(file => file.Path).ToArray();
                });
            }
            finally { deferral.Complete(); }
            if (paths != null) await GuardAsync(() => ReviewBenchAsync(paths));
        };
    }

    private async Task ReviewBenchAsync(string[] paths)
    {
        if (opening || exporting) throw new InvalidOperationException("Finish the current file operation first.");
        opening = true;
        try
        {
            string original = input;
            var text = await CallAsync(new { op = "open", paths });
            if (original != input) { Notify("Input changed. Open the file again to replace it."); return; }
            if (input.Length != 0 && !await ConfirmAsync("Replace the current input?",
                $"Open {Path.GetFileName(paths[0])}? This discards the current input, results and editor undo history.", "Open")) return;
            ReplaceInput(text.GetString() ?? "", true);
            if (editorHost.Content is TextBox editor) editor.Focus(FocusState.Programmatic);
        }
        finally { opening = false; }
    }

    private void ReplaceInput(string text, bool review = false)
    {
        input = text;
        awaitingReview = review && text.Length != 0;
        selectedView = "Preview";
        var editor = new TextBox
        {
            AcceptsReturn = true, Text = text, PlaceholderText = "Type, paste or drop a local UTF-8 file…", MinHeight = 288,
            Height = 320, TextWrapping = TextWrapping.Wrap,
            IsSpellCheckEnabled = false, IsTextPredictionEnabled = false, FontFamily = new FontFamily("Cascadia Mono, Consolas")
        };
        AutomationProperties.SetName(editor, "Input to inspect");
        editor.BeforeTextChanging += (_, args) =>
        {
            if (args.NewText.Contains('\0') || Encoding.UTF8.GetByteCount(args.NewText) > 256 * 1024)
            {
                args.Cancel = true;
                Notify("Edit cancelled. Enter up to 256 KiB of UTF-8 text without NUL characters.", InfoBarSeverity.Warning);
            }
        };
        // Preserve exact file line endings until the user changes the normalized editor text.
        var previous = editor.Text;
        editor.TextChanging += (_, _) =>
        {
            if (!ReferenceEquals(editorHost.Content, editor) || editor.Text == previous) return;
            previous = input = editor.Text;
            awaitingReview = false;
            InvalidateAnalysis();
        };
        editorHost.Content = editor;
        InvalidateAnalysis();
    }

    private static TextBlock Hint(string message)
    {
        var block = Caption(message);
        block.TextWrapping = TextWrapping.Wrap;
        return block;
    }

    private void InvalidateAnalysis()
    {
        generation++;
        debounce.Stop();
        int bytes = Encoding.UTF8.GetByteCount(input);
        sizeHint.Text = $"{bytes:N0} / 262,144 UTF-8 bytes  ·  In memory only";
        if (bytes == 0)
        {
            inspector.Content = new StackPanel { Spacing = 12, Children =
            {
                Heading("Preview"), Hint("Add text or open a local UTF-8 document. Choose any cell to copy it, or select a transformation to preview the output.")
            }};
        }
        else if (bytes > 256 * 1024) ShowProblem("Input exceeds the 256 KiB limit. Shorten it before analyzing.");
        else if (awaitingReview)
            inspector.Content = Hint("File loaded. Review the input and format, then choose Analyze or press Ctrl+Enter.");
        else
        {
            inspector.Content = Hint("Analyzing locally…");
            debounce.Start();
        }
    }

    private void ShowProblem(string message) => inspector.Content = new InfoBar
    {
        IsOpen = true, IsClosable = false, Title = "Check the input", Message = message, Severity = InfoBarSeverity.Warning
    };

    private async Task AnalyzeAsync()
    {
        debounce.Stop();
        if (input.Length == 0 || Encoding.UTF8.GetByteCount(input) > 256 * 1024) return;
        awaitingReview = false;
        long requested = ++generation;
        inspector.Content = Hint("Analyzing locally…");
        try
        {
            var reply = await CallAsync(new
            {
                op = "analyze", kind = mode, text = input,
                unit = mode == 5 ? Math.Max(0, units.SelectedIndex) : 0,
                encoding = mode == 4 ? Math.Max(0, encoding.SelectedIndex) : 0,
                form = mode == 4 && form.IsChecked == true
            });
            if (requested == generation && reply.Deserialize<Analysis>(AnalysisJson) is Analysis doc)
                ShowAnalysis(doc, requested);
        }
        catch (PreviewException error)
        {
            if (requested == generation) ShowProblem(error.Message);
        }
    }

    private static void CopyValue(string value)
    {
        if (value.Contains('\0')) throw new ArgumentException("The clipboard cannot hold NUL characters. Export the result instead.");
        var package = new DataPackage();
        package.SetText(value);
        if (!Clipboard.SetContentWithOptions(package, new ClipboardContentOptions { IsAllowedInHistory = false, IsRoamable = false }))
            throw new InvalidOperationException("Clipboard unavailable. Try copying again.");
    }

    private static string TransformHint(string format, string name) => (format, name) switch
    {
        (_, "Escape") => "Quote the exact input, including line breaks, as one JSON string.",
        (_, "Unescape") => "Extract the original text from a JSON string.",
        ("CSV", "Format") => "Quote every field and separate records with CRLF.",
        ("CSV", "Compact") => "Quote only when necessary and separate records with CRLF.",
        ("CSV", "JSON rows") => "Each row becomes an array of strings. The first row is data.",
        ("URL & query", "Format") => "JSON components with ordered query pairs, including repeated keys.",
        ("URL & query", "Compact") => "Normalize the URL or form query without making a request.",
        ("Timestamp", "Format") => "UTC with a Z suffix and up to nanosecond precision.",
        ("Timestamp", "Compact") => "Basic ISO 8601 notation in UTC.",
        ("Timestamp", _) => "Decimal Unix time, preserving subsecond precision.",
        ("Plain text", "Format") => "Normalize line endings to LF without trimming.",
        ("Plain text", "Compact") => "Trim and collapse whitespace into single spaces.",
        (_, "Encode") => "Percent-encode the input as one UTF-8 component.",
        (_, "Decode") => "Decode one layer of UTF-8 percent escapes.",
        (_, "Compact") => "Remove JSON whitespace outside strings.",
        _ => "Indent JSON without changing string escapes or number tokens."
    };

    private void ShowAnalysis(Analysis doc, long requested)
    {
        var content = new StackPanel { Spacing = 10 };
        var views = new[] { "Preview" }.Concat(doc.Outputs.Select(o => o.Name)).ToArray();
        var view = new ComboBox { ItemsSource = views, SelectedIndex = Math.Max(0, Array.IndexOf(views, selectedView)), MinWidth = 130 };
        AutomationProperties.SetName(view, "Preview or transformation");
        content.Children.Add(Row(Heading(doc.Kind), new Grid(), view));
        content.Children.Add(Hint(doc.Summary));
        var detail = new StackPanel { Spacing = 10 };
        content.Children.Add(detail);
        void Render()
        {
            if (view.SelectedIndex < 0 || generation != requested) return;
            selectedView = views[view.SelectedIndex];
            Transform output = doc.Outputs[Math.Max(0, view.SelectedIndex - 1)];
            bool IsCurrent() => requested == generation && view.SelectedIndex >= 0 && doc.Outputs[Math.Max(0, view.SelectedIndex - 1)] == output;
            detail.Children.Clear();
            if (view.SelectedIndex == 0)
            {
                detail.Children.Add(Hint("Select a cell to copy its exact value. Copy and Export below use " + output.Name + "."));
                if (doc.Limited) detail.Children.Add(Hint("Table preview limited to 500 rows, 32 columns and 4 KiB paths. Output remains complete."));
                detail.Children.Add(Table(doc));
            }
            else
            {
                detail.Children.Add(Hint(TransformHint(doc.Kind, output.Name)));
                if (output.Truncated) detail.Children.Add(Hint("Showing a prefix. Copy and Export use the complete result."));
                var preview = new TextBox
                {
                    AcceptsReturn = true, Text = output.Preview.Replace('\0', '␀'), Height = 274,
                    IsReadOnly = true, IsSpellCheckEnabled = false, TextWrapping = TextWrapping.Wrap,
                    FontFamily = new FontFamily("Cascadia Mono, Consolas")
                };
                AutomationProperties.SetName(preview, $"{output.Name} output");
                detail.Children.Add(preview);
            }
            var copy = ActionButton("Copy", async () =>
            {
                if (!IsCurrent()) return;
                var text = await CallAsync(new { op = "copy", revision = doc.Revision, name = output.Name });
                if (!IsCurrent()) return;
                CopyValue(text.GetString() ?? "");
                Notify($"Copied {output.Name}.", InfoBarSeverity.Success);
            }, true);
            copy.IsEnabled = output.Copy;
            Shortcut(copy, VirtualKey.C, true);
            detail.Children.Add(Row(Label($"{output.Name}  ·  {output.Bytes:N0} bytes"), new Grid(), copy));
            var name = new TextBox { Text = exportName, MaxLength = 100 };
            name.TextChanged += (_, _) => exportName = name.Text;
            AutomationProperties.SetName(name, "Export name without extension");
            var save = ActionButton("Export in…", async () =>
            {
                string stem = name.Text.Trim();
                if (stem.Length == 0 || stem.IndexOfAny(Path.GetInvalidFileNameChars()) != -1) throw new ArgumentException("Choose a valid filename.");
                if (await OpenFolderAsync() is not string folder || !IsCurrent()) return;
                string path = Path.Combine(folder, stem + "." + output.Ext);
                exporting = true;
                try { await CallAsync(new { op = "export", revision = doc.Revision, name = output.Name, path }); }
                finally { exporting = false; }
                Notify($"Created {path}", InfoBarSeverity.Success);
            });
            Shortcut(save, VirtualKey.S);
            detail.Children.Add(Row(Caption("Name"), name, new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8,
                Children = { Caption("." + output.Ext), save } }));
        }
        view.SelectionChanged += (_, _) => Render();
        Render();
        inspector.Content = content;
    }

    private StackPanel Table(Analysis doc)
    {
        const int pageSize = 12;
        int offset = 0;
        var filter = new TextBox { PlaceholderText = "Filter preview rows…" };
        AutomationProperties.SetName(filter, "Filter preview rows");
        var scroll = new ScrollViewer
        {
            HorizontalScrollMode = ScrollMode.Enabled, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto, Height = 220
        };
        var previous = IconButton("\uE76B", "Previous rows");
        var next = IconButton("\uE76C", "Next rows");
        var status = Caption("");
        status.VerticalAlignment = VerticalAlignment.Center;
        var grid = new Grid { ColumnSpacing = 4, RowSpacing = 2 };
        scroll.Content = grid;
        foreach (var title in doc.Headers)
            grid.ColumnDefinitions.Add(new() { Width = new GridLength(doc.Headers.Length > 2 ? 144 : 180) });
        void Render()
        {
            var rows = doc.Rows.Where(row => row.Any(value => value.Contains(filter.Text, StringComparison.OrdinalIgnoreCase))).ToArray();
            previous.IsEnabled = offset > 0;
            next.IsEnabled = offset + pageSize < rows.Length;
            status.Text = rows.Length == 0 ? "No matching rows" : $"{offset + 1}–{Math.Min(rows.Length, offset + pageSize)} of {rows.Length}";
            grid.Children.Clear();
            grid.RowDefinitions.Clear();
            foreach (var row in new[] { doc.Headers }.Concat(rows.Skip(offset).Take(pageSize)))
            {
                int index = grid.RowDefinitions.Count;
                grid.RowDefinitions.Add(new() { Height = GridLength.Auto });
                for (int col = 0; col < row.Length; col++)
                {
                    string value = row[col];
                    FrameworkElement cell;
                    if (index == 0) cell = Label(value);
                    else
                    {
                        string shown = value.Length == 0 ? "(empty)" : value.Replace("\r", "\\r").Replace("\n", "\\n").Replace("\t", "\\t").Replace("\0", "\\0");
                        var button = ActionButton("", () =>
                        {
                            CopyValue(value);
                            Notify("Copied cell.", InfoBarSeverity.Success);
                            return Task.CompletedTask;
                        });
                        button.Content = new TextBlock { Text = shown, TextTrimming = TextTrimming.CharacterEllipsis };
                        button.HorizontalAlignment = HorizontalAlignment.Stretch;
                        button.HorizontalContentAlignment = HorizontalAlignment.Stretch;
                        string brief = shown.Length > 240 ? shown[..240] + "…" : shown;
                        ToolTipService.SetToolTip(button, brief);
                        AutomationProperties.SetName(button, $"Copy {doc.Headers[col]}: {brief}");
                        cell = button;
                    }
                    Grid.SetColumn(cell, col);
                    Grid.SetRow(cell, index);
                    grid.Children.Add(cell);
                }
            }
            scroll.ChangeView(null, 0, null);
        }
        filter.TextChanged += (_, _) => { offset = 0; Render(); };
        previous.Click += (_, _) => { offset -= pageSize; Render(); };
        next.Click += (_, _) => { offset += pageSize; Render(); };
        Render();
        return new StackPanel { Spacing = 6, Children = { filter, scroll, Row(previous, status, next) } };
    }

    partial void OnPreviewClosed() => debounce.Stop();
}
