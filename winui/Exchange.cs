using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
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
        if (Reviewing) ReviewImport(library.GetProperty("review"));
        else exchangePage.Children.Add(Card(Stack(Heading("Add timelines"),
            Detail("Drop one Timeline JSON backup or UTF-8 CSV up to 8 MiB, or press Ctrl+O. Review before adding new timelines. Existing names receive a number."),
            Caption("CSV header: title,start,end,lane,notes"),
            Detail("Title and start are required. Use YYYY-MM-DD. A blank end creates a milestone. Empty lanes become General."))));
        if (!HasTimeline) return;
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
            _ => $"Include all {Timelines.GetArrayLength()} timelines, including changes held in memory. Pending imports are excluded."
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
        exchangePage.Children.Add(Card(Stack(Heading("Save a separate copy"), Columns(choice, filename), description,
            Detail("Exports are unencrypted. Choose a private folder. Existing files are never replaced."), save)));
    }

    private void ReviewImport(JsonElement review)
    {
        var incoming = review.GetProperty("timelines");
        var names = incoming.EnumerateArray().Select(t => $"{Text(t, "name")}    ·    {t.GetProperty("events").GetArrayLength()} events").ToArray();
        var target = Choice("Names after import", names);
        var details = Stack();
        void Show(int offset)
        {
            details.Children.Clear();
            if (target.SelectedIndex < 0) return;
            var items = incoming[target.SelectedIndex].GetProperty("events");
            int count = items.GetArrayLength();
            if (count == 0) { details.Children.Add(Caption("This timeline is empty.")); return; }
            var last = items.EnumerateArray().Select(item => Text(item, "end") is { Length: > 0 } end
                ? end : Text(item, "start")).Max(StringComparer.Ordinal);
            details.Children.Add(Caption($"{Text(items[0], "start")} – {last}    ·    {count:N0} events"));
            if (count > EventPageSize)
                details.Children.Add(Pager(offset, count, EventPageSize, "events", Show));
            var list = new ListView { MaxHeight = 195 };
            AutomationProperties.SetName(list, "Events in the import review");
            var selected = Detail("");
            for (int i = offset; i < Math.Min(count, offset + EventPageSize); i++)
            {
                var item = items[i];
                list.Items.Add($"{Text(item, "start")}   ·   {Text(item, "title")}   ·   {Text(item, "lane")}");
            }
            list.SelectionChanged += (_, _) =>
            {
                if (list.SelectedIndex < 0) return;
                var item = items[offset + list.SelectedIndex];
                string dates = Text(item, "start") + (Text(item, "end") is { Length: > 0 } end ? $" – {end}" : " · Milestone");
                selected.Text = $"{Text(item, "title")}   ·   {Text(item, "lane")}\n{dates}\n{Text(item, "notes")}";
            };
            list.SelectedIndex = 0;
            details.Children.Add(list);
            details.Children.Add(new ScrollViewer { Content = selected, MaxHeight = 95 });
        }
        target.SelectionChanged += (_, _) => Show(0);
        Show(0);
        var revision = Revision;
        var add = ActionButton("Add all timelines", async () =>
        {
            if (!await ConfirmAsync("Add the reviewed timelines?",
                $"Add {names.Length} new timelines and {Text(review, "count")} events to this library? Existing timelines will not be replaced.", "Add")) return;
            await Change(new { op = "accept", revision, confirmed = true });
            GoTo(0);
        }, true);
        exchangePage.Children.Add(Card(Stack(Heading($"Review {names.Length} timelines  ·  {Text(review, "count")} events"),
            Detail(Text(review, "path")), target, details, Bar(add, ActionButton("Cancel import", () => Change(new { op = "cancel", revision }, true))))));
    }
}
