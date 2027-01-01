using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Windows.ApplicationModel.DataTransfer;
using Windows.Storage;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private async Task StopTransfer()
    {
        if (!transferring || stopping) return;
        stopping = true;
        Progress("Cancelling and cleaning up…");
        await CallAsync(new { op = "cancel_transfer", revision = Revision });
    }

    private async Task<JsonElement?> Transfer(object request, string status)
    {
        if (busy || drafting) throw new InvalidOperationException("Finish the current operation first.");
        busy = transferring = true;
        Progress(status);
        try
        {
            var reply = await CallAsync(request);
            while (reply.GetProperty("busy").GetBoolean())
            {
                await Task.Delay(80);
                reply = await CallAsync(new { op = "transfer_status", revision = Revision });
            }
            if (reply.TryGetProperty("cancelled", out var cancelled) && cancelled.GetBoolean())
            {
                Notify("Transfer cancelled. The library is unchanged.");
                return null;
            }
            return reply.GetProperty("result");
        }
        finally
        {
            busy = transferring = stopping = false;
            Progress();
        }
    }

    private async Task Inspect()
    {
        CheckEditable();
        if (busy || drafting) return;
        string? path;
        drafting = true;
        try { path = await OpenFileAsync(".json", ".csv"); }
        finally { drafting = false; }
        if (path != null) await ReviewInput([path]);
    }

    private async Task ReviewInput(string[] paths)
    {
        if (busy || drafting) throw new InvalidOperationException("Finish the current action before importing.");
        if (paths.Length != 1 || !LocalInputPaths(paths))
            throw new InvalidDataException("Choose one local JSON or CSV file.");
        if (!Ready) await LoadLibrary();
        CheckEditable();
        var review = await Transfer(new { op = "preview", revision = Revision, paths }, "Reading import…");
        if (review == null) return;
        await Display(review.Value, true);
        GoTo(3);
    }

    private void EnableDrop()
    {
        Root.AllowDrop = true;
        Root.DragOver += (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            args.Handled = true;
            args.AcceptedOperation = busy || drafting || hostDialog || Reviewing ? DataPackageOperation.None : DataPackageOperation.Copy;
            args.DragUIOverride.Caption = "Review a timeline import";
        };
        Root.Drop += async (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            args.Handled = true;
            if (busy || drafting || hostDialog || hostCheckingClose) return;
            await GuardAsync(async () =>
            {
                string path;
                var deferral = args.GetDeferral();
                try
                {
                    var items = await args.DataView.GetStorageItemsAsync();
                    if (items.Count != 1 || items[0] is not StorageFile file || string.IsNullOrWhiteSpace(file.Path))
                        throw new InvalidDataException("Drop one local JSON or CSV file, not a folder.");
                    path = file.Path;
                }
                finally { deferral.Complete(); }
                if (!hostClosing && !hostCheckingClose && !hostDialog) await ReviewInput([path]);
            });
        };
    }

    private void RenderExchange()
    {
        Status(exchangePage);
        Border? import = null;
        if (Reviewing) ReviewImport(library.GetProperty("review"));
        else
        {
            var header = Detail("title,start,end,lane,notes");
            header.IsTextSelectionEnabled = true;
            import = Card(Stack(Heading("Add timelines"),
                Detail("Drop one Timeline JSON backup or UTF-8 CSV up to 8 MiB, or press Ctrl+O."),
                Wrapped(Caption("Review the file before adding new timelines. Names already in use receive a number.")),
                RustyUi.Inset(TwoLines(Caption("CSV header"), header)),
                Detail("Title and start are required. Use YYYY-MM-DD. A blank end creates a milestone. Empty lanes become General.")));
        }
        if (!HasTimeline)
        {
            if (import != null) exchangePage.Children.Add(import);
            return;
        }
        string active = Text(CurrentTimeline, "name");
        var choice = Choice("Contents", Entries.GetArrayLength() == 0
            ? ["All timelines · JSON backup", "Active timeline · JSON"]
            : ["All timelines · JSON backup", "Active timeline · JSON", "Active timeline · CSV"]);
        var filename = new TextBox { Header = "New filename", Text = "Timeline backup", MaxLength = 160 };
        var description = Detail("");
        void Describe() => description.Text = choice.SelectedIndex switch
        {
            1 => $"All events from “{active}”, including filtered events, in lossless Timeline JSON.",
            2 => $"All events from “{active}”. Formula-like text is prefixed with an apostrophe for spreadsheets. Use JSON for a lossless copy.",
            _ => $"Back up the library ({Amount(Timelines.GetArrayLength(), "timeline")}), including changes held in memory. Pending imports are excluded."
        };
        choice.SelectionChanged += (_, _) => Describe();
        Describe();
        var save = ActionButton("Review export", async () =>
        {
            if (!CanInteract) return;
            string name = filename.Text.Trim();
            if (name.Length == 0 || name.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0)
                throw new InvalidDataException("Enter a filename without a directory.");
            string format = choice.SelectedIndex switch { 2 => "csv", 1 => "json", _ => "backup" };
            string extension = format == "csv" ? ".csv" : ".json";
            if (!name.EndsWith(extension, StringComparison.OrdinalIgnoreCase)) name += extension;
            var revision = Revision;
            drafting = true;
            string? folder;
            try { folder = await OpenFolderAsync(); }
            finally { drafting = false; }
            if (folder == null) return;
            string path = Path.Combine(folder, name);
            if (!LocalInputPaths([path])) throw new InvalidDataException("Choose a folder on a local drive.");
            if (!await ConfirmAsync("Create a new export?", $"{description.Text}\n\n{path}\n\nThe file will be unencrypted. Existing files are never replaced.", "Export")) return;
            if (await Transfer(new { op = "export", revision, path, format, confirmed = true }, "Writing export…") != null)
                Notify($"Created {path}.", InfoBarSeverity.Success);
        }, true);
        var export = Card(Stack(Heading("Save a separate copy"), RustyUi.Pair(choice, filename, 530, 1.18), description,
            Wrapped(Caption("Exports are unencrypted. Choose a private folder. Existing files are never replaced.")), save));
        exchangePage.Children.Add(import == null ? export : RustyUi.Pair(import, export, 755, .92));
    }

    private void ReviewImport(JsonElement review)
    {
        var incoming = review.GetProperty("timelines");
        var names = incoming.EnumerateArray().Select(t => $"{Text(t, "name")}    ·    {Amount(t.GetProperty("events").GetArrayLength(), "event")}").ToArray();
        var target = Choice("Names after import", names);
        var details = Stack();
        void Show(int offset)
        {
            details.Children.Clear();
            if (target.SelectedIndex < 0) return;
            var items = incoming[target.SelectedIndex].GetProperty("events");
            int count = items.GetArrayLength();
            if (count == 0)
            {
                details.Children.Add(RustyUi.Empty("\uE9D2", "No events in this timeline",
                    "Importing will create an empty history. You can add events after the import."));
                return;
            }
            var last = items.EnumerateArray().Select(item => Text(item, "end") is { Length: > 0 } end
                ? end : Text(item, "start")).Max(StringComparer.Ordinal);
            details.Children.Add(Wrapped(Caption($"{Text(items[0], "start")} – {last}    ·    {Amount(count, "event")}")));
            if (count > EventPageSize)
                details.Children.Add(Pager(offset, count, EventPageSize, "events", Show));
            var page = items.EnumerateArray().Skip(offset).Take(EventPageSize).ToArray();
            var (table, list) = EventTable(page, 245, "Events in the import review");
            var selected = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalAlignment = VerticalAlignment.Top };
            list.SelectionChanged += (_, _) =>
            {
                if (list.SelectedIndex < 0) return;
                var item = page[list.SelectedIndex];
                string dates = Text(item, "start") + (Text(item, "end") is { Length: > 0 } end ? $" – {end}" : " · Milestone");
                var entry = Stack(Wrapped(Heading(Text(item, "title"))), TwoLines(Detail(dates), Wrapped(Caption(Text(item, "lane")))));
                if (Text(item, "notes") is { Length: > 0 } text)
                {
                    var notes = Detail(text);
                    notes.IsTextSelectionEnabled = true;
                    entry.Children.Add(new ScrollViewer { Content = notes, MaxHeight = 145 });
                }
                selected.Content = RustyUi.Inset(entry);
            };
            list.SelectedIndex = 0;
            details.Children.Add(RustyUi.Pair(table, selected, 725, 1.6));
        }
        target.SelectionChanged += (_, _) => Show(0);
        Show(0);
        var revision = Revision;
        string histories = Amount(names.Length, "timeline"), events = Amount(review.GetProperty("count").GetInt32(), "event");
        var add = ActionButton(names.Length == 1 ? "Add timeline" : "Add all timelines", async () =>
        {
            if (!await ConfirmAsync("Add the reviewed timelines?",
                $"Add {histories} with {events} to this library? Existing timelines will not be replaced.", "Add")) return;
            await Change(new { op = "accept", revision, confirmed = true });
            GoTo(0);
        }, true);
        var source = Wrapped(Caption(Text(review, "path")));
        source.IsTextSelectionEnabled = true;
        exchangePage.Children.Add(Card(Stack(Wrapped(Heading($"Review {histories}  ·  {events}")),
            source, target, details, RustyUi.Toolbar(add, ActionButton("Cancel import", () => Change(new { op = "cancel", revision }, true))))));
    }
}
