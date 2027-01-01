using System.Globalization;
using System.Text;
using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.Globalization;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly StackPanel chartPage = new() { Spacing = 12 };
    private readonly StackPanel eventsPage = new() { Spacing = 12 };
    private readonly StackPanel libraryPage = new() { Spacing = 12 };
    private readonly StackPanel exchangePage = new() { Spacing = 12 };
    private readonly List<(Grid panel, TextBlock message, ProgressBar meter, Button cancel, ScrollViewer body)> progressBars = [];
    private JsonElement library, chart;
    private bool busy, drafting, transferring, stopping;
    private int? selection;
    private bool Ready => library.ValueKind == JsonValueKind.Object;
    private bool HasTimeline => Ready && library.GetProperty("active").ValueKind == JsonValueKind.Number;
    private bool Reviewing => Ready && library.TryGetProperty("review", out _);
    private string SaveIssue => Ready ? Text(library, "issue") : "";
    private ulong Revision => library.GetProperty("revision").GetUInt64();
    private JsonElement Timelines => library.GetProperty("timelines");
    private JsonElement CurrentTimeline => Timelines[library.GetProperty("active").GetInt32()];
    private JsonElement Entries => library.GetProperty("events");
    private string[] Lanes => library.GetProperty("lanes").EnumerateArray().Select(lane => lane.ToString()).ToArray();

    private static string Text(JsonElement data, string key) => data.GetProperty(key).ToString();
    private static TextBlock Detail(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap };
    private static string Iso(DateOnly day) => day.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture);
    private static string Amount(int count, string unit) => $"{count:N0} {unit}{(count == 1 ? "" : "s")}";

    private static TextBlock Wrapped(TextBlock text)
    {
        text.TextTrimming = TextTrimming.None;
        text.TextWrapping = TextWrapping.Wrap;
        return text;
    }

    private static StackPanel Stack(params UIElement[] elements)
    {
        var panel = new StackPanel { Spacing = 8 };
        foreach (var element in elements) panel.Children.Add(element);
        return panel;
    }

    private static StackPanel TwoLines(TextBlock primary, TextBlock secondary)
    {
        var panel = Stack(primary, secondary);
        panel.Spacing = 2;
        return panel;
    }

    private static Border TableHead(Grid columns)
    {
        var header = RustyUi.Inset(columns);
        header.Padding = new Thickness(12, 7, 14, 7);
        return header;
    }

    private static ComboBox Choice(string header, string[] items, int selected = 0) =>
        new() { Header = header, ItemsSource = items, SelectedIndex = selected, HorizontalAlignment = HorizontalAlignment.Stretch };

    private Button Jump(string label, int page) => ActionButton(label, () => { GoTo(page); return Task.CompletedTask; });
    private Button NewTimeline() => ActionButton("New timeline", () => NameTimeline(null), true);
    private Button NewEvent() => ActionButton("Add event", () => EventDialog(), true);

    private void BuildPages()
    {
        ReceivePathsAsync = ReviewInput;
        EnableDrop();
        EnableTimelineKeys();
        EnableChartResize();
        InitFilters();
        CanClosePreviewAsync = async () =>
        {
            if (transferring)
            {
                if (!stopping && await ConfirmAsync("Cancel this transfer?",
                    "Wait for Timeline to finish cleaning up before closing the window.", "Cancel transfer")) await StopTransfer();
                return false;
            }
            if (busy || drafting) return false;
            if (SaveIssue.Length != 0)
                return await ConfirmAsync("Discard unsaved library changes?",
                    "The last save failed. Cancel to retry or export a backup. Discard also closes any pending import review.", "Discard");
            return !Reviewing || await ConfirmAsync("Discard this import review?",
                "The reviewed timelines have not been added. The source file stays unchanged.", "Discard");
        };
        void Page(string name, string glyph, StackPanel body, UIElement actions, Func<Task>? onShow = null)
        {
            var progress = new ProgressBar { VerticalAlignment = VerticalAlignment.Center };
            AutomationProperties.SetName(progress, "Updating the local timeline library");
            var cancel = ActionButton("Cancel transfer", StopTransfer);
            var message = Caption("");
            var indicator = Row(message, progress, cancel);
            indicator.Visibility = Visibility.Collapsed;
            var scroll = new ScrollViewer { Content = body };
            progressBars.Add((indicator, message, progress, cancel, scroll));
            body.Children.Add(Card(Stack(Heading("Opening the library"), Detail("Reading your local timelines."),
                ActionButton("Retry loading", LoadLibrary))));
            var frame = new Grid { RowSpacing = 5 };
            frame.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            frame.RowDefinitions.Add(new RowDefinition());
            Grid.SetRow(scroll, 1);
            frame.Children.Add(indicator);
            frame.Children.Add(scroll);
            AddPage(name, glyph, frame, onShow, actions);
        }
        Page("Timeline", "\uE9D2", chartPage, RustyUi.Toolbar(Jump("Library", 2), NewEvent()), ShowTimeline);
        Page("Events", "\uE8FD", eventsPage, RustyUi.Toolbar(Jump("Timeline", 0), NewEvent()));
        Page("Library", "\uE8F1", libraryPage, RustyUi.Toolbar(Jump("Exchange", 3), NewTimeline()));
        Page("Exchange", "\uE8B5", exchangePage, RustyUi.Toolbar(Jump("Library", 2), ActionButton("Choose import", Inspect, true)));
    }

    private void Progress(string? status = null)
    {
        foreach (var row in progressBars)
        {
            row.meter.IsIndeterminate = status != null;
            row.panel.Visibility = ShowIf(status != null);
            row.message.Text = status ?? "";
            row.cancel.Visibility = ShowIf(transferring && !stopping);
            row.body.IsEnabled = status == null;
        }
    }

    private async Task<JsonElement> Send(object request, bool progress = true)
    {
        if (busy) throw new InvalidOperationException("Finish the current operation first.");
        busy = true;
        if (progress) Progress("Updating the local library…");
        try { return await CallAsync(request); }
        finally
        {
            if (progress) Progress();
            busy = false;
        }
    }

    private async Task LoadLibrary()
    {
        if (Ready || busy) return;
        try { await Change(new { op = "state" }); }
        catch (PreviewException)
        {
            foreach (var page in new[] { chartPage, eventsPage, libraryPage, exchangePage })
            {
                page.Children.Clear();
                page.Children.Add(Card(Stack(Heading("The library could not be opened"),
                    Detail("Check access to the local data folder. Unreadable files will not be replaced."),
                    ActionButton("Retry loading", LoadLibrary, true))));
            }
            throw;
        }
    }

    private void CheckEditable()
    {
        if (!Ready) throw new InvalidOperationException("Load the library first.");
        if (busy || drafting) throw new InvalidOperationException("Finish the current action first.");
        if (Reviewing)
        {
            GoTo(3);
            throw new InvalidOperationException("Finish or cancel the pending import before editing the library.");
        }
    }

    private async Task Change(object request, bool keepView = false) => await Display(await Send(request), keepView);

    private async Task Display(JsonElement state, bool keepView = false)
    {
        int? focus = state.GetProperty("selected").ValueKind == JsonValueKind.Number ? state.GetProperty("selected").GetInt32() : null;
        int? center = keepView && HasChart ? CenterDay : null;
        int? days = (keepView || focus.HasValue) && HasChart ? DaysVisible : null;
        if (!keepView)
        {
            selection = focus;
            if (!focus.HasValue) filters = new();
        }
        library = state;
        chart = default;
        ResetViews();
        foreach (var page in new[] { chartPage, eventsPage, libraryPage, exchangePage }) page.Children.Clear();
        RenderLibrary();
        RenderExchange();
        if (HasTimeline && Entries.GetArrayLength() > 0)
        {
            await ShowView(filters, center, days, focus: focus);
            return;
        }
        foreach (var page in new[] { chartPage, eventsPage })
        {
            Status(page);
            if (HasTimeline)
                page.Children.Add(Stack(RustyUi.Empty("\uE9D2", "Add the first event",
                    "Use a milestone for one date or a span for a range of dates. Both ends count."), NewEvent()));
            else
                page.Children.Add(Stack(RustyUi.Empty("\uE9D2", "Start a history",
                    "Create a timeline for a project, trip or life story. Timeline only shows events you enter, never your computer activity."),
                    RustyUi.Toolbar(NewTimeline(), Jump("Import a history", 3))));
        }
    }

    private void Status(StackPanel page)
    {
        if (SaveIssue.Length != 0)
            page.Children.Add(Card(Stack(Heading("Changes are in memory only"), Detail(SaveIssue),
                RustyUi.Toolbar(ActionButton("Retry save", () => Change(new { op = "save", revision = Revision }, true), true),
                    Jump("Make a backup", 3), ActionButton("Reload", Reload)))));
        if (Reviewing && page != exchangePage)
            page.Children.Add(Card(Stack(Detail("An import is waiting for review."), Jump("Finish import", 3))));
        if (page != exchangePage)
        {
            var undo = ActionButton("Undo", () => Change(new { op = "undo", revision = Revision }));
            var redo = ActionButton("Redo", () => Change(new { op = "redo", revision = Revision }));
            undo.IsEnabled = !Reviewing && library.GetProperty("can_undo").GetBoolean();
            redo.IsEnabled = !Reviewing && library.GetProperty("can_redo").GetBoolean();
            ToolTipService.SetToolTip(undo, "Undo the last library change (Ctrl+Z)");
            ToolTipService.SetToolTip(redo, "Redo the last undone change (Ctrl+Y)");
            var heading = Heading(page == libraryPage ? $"{Amount(Timelines.GetArrayLength(), "timeline")}  ·  {Amount(library.GetProperty("count").GetInt32(), "event")}"
                : HasTimeline ? Text(CurrentTimeline, "name") : "Your library");
            ToolTipService.SetToolTip(heading, heading.Text);
            FrameworkElement current = heading;
            if (page != libraryPage && Timelines.GetArrayLength() > 1)
            {
                var revision = Revision;
                int active = library.GetProperty("active").GetInt32();
                var choose = new ComboBox
                {
                    ItemsSource = Timelines.EnumerateArray().Select(t => Text(t, "name")).ToArray(),
                    SelectedIndex = active, HorizontalAlignment = HorizontalAlignment.Stretch, IsEnabled = !Reviewing
                };
                AutomationProperties.SetName(choose, "Active timeline");
                choose.SelectionChanged += async (_, _) =>
                {
                    int index = choose.SelectedIndex;
                    if (index < 0 || index == active || Revision != revision) return;
                    if (CanInteract) await GuardAsync(() => Change(new { op = "open", revision, index }));
                    if (Revision == revision) choose.SelectedIndex = active;
                };
                current = choose;
            }
            var status = RustyUi.Badge(SaveIssue.Length == 0 ? "Saved locally" : "Not saved");
            status.Margin = new Thickness(0, 5, 0, 0);
            var actions = RustyUi.Toolbar(status, undo, redo);
            actions.HorizontalAlignment = HorizontalAlignment.Right;
            page.Children.Add(RustyUi.Pair(current, actions, 520, 1.2));
        }
    }

    private async Task Reload()
    {
        if (await ConfirmAsync("Reload the saved library?",
            "Discard unsaved changes, pending imports and this session’s undo history? Export a JSON backup first if you need a copy.", "Reload"))
            await Change(new { op = "reload", revision = Revision, confirmed = true });
    }

    private void RenderLibrary()
    {
        Status(libraryPage);
        if (!HasTimeline)
        {
            libraryPage.Children.Add(Stack(RustyUi.Empty("\uE8F1", "No timelines yet",
                "Start a new history or review a JSON backup or CSV file before adding it."),
                RustyUi.Toolbar(NewTimeline(), Jump("Import a history", 3))));
            return;
        }
        int active = library.GetProperty("active").GetInt32();
        var list = new ListView { ItemContainerStyle = StyleFor("ResultItem"), MaxHeight = 385 };
        AutomationProperties.SetName(list, "Histories in this library");
        static Grid HistoryRow(FrameworkElement name, string lanes, string events, bool header = false) =>
            RustyUi.Cells((name, 2.6), (RustyUi.Cell(lanes, true, header), .7), (RustyUi.Cell(events, true, header), .8));
        var columns = TableHead(HistoryRow(RustyUi.Cell("Timeline", muted: true), "Lanes", "Events", true));
        foreach (var history in Timelines.EnumerateArray())
        {
            string name = Text(history, "name");
            string range = Text(history, "range") is { Length: > 0 } dates ? dates : "No dates yet";
            string lanes = Text(history, "lanes"), count = Text(history, "count");
            string state = list.Items.Count == active ? "Active   ·   " : "";
            var row = HistoryRow(TwoLines(RustyUi.Cell(name), RustyUi.Cell(state + range, muted: true)), lanes, count);
            AutomationProperties.SetName(row, $"{state}{name}, {range}, {lanes} lanes, {count} events");
            list.Items.Add(row);
        }
        list.SelectedIndex = active;
        list.Loaded += (_, _) => { if (list.SelectedItem != null) list.ScrollIntoView(list.SelectedItem); };
        var details = Stack();
        void Select()
        {
            details.Children.Clear();
            int index = list.SelectedIndex;
            if (index < 0) return;
            var item = Timelines[index];
            string name = Text(item, "name");
            var open = ActionButton("Open", async () =>
            {
                if (index != active) await Change(new { op = "open", revision = Revision, index });
                GoTo(0);
            }, true);
            var duplicate = ActionButton("Duplicate", async () =>
            {
                await Change(new { op = "duplicate", revision = Revision, index });
                GoTo(0);
            });
            var remove = ActionButton("Delete", async () =>
            {
                if (await ConfirmAsync("Delete this timeline?", $"Remove “{name}” and {Amount(item.GetProperty("count").GetInt32(), "event")}? Consider exporting first. Undo is available only in this session.", "Delete"))
                    await Change(new { op = "remove", revision = Revision, index, confirmed = true });
            });
            var rename = ActionButton("Rename", () => NameTimeline(index));
            open.IsEnabled = index == active || !Reviewing;
            rename.IsEnabled = duplicate.IsEnabled = remove.IsEnabled = !Reviewing;
            details.Children.Add(Wrapped(Heading(name)));
            details.Children.Add(Detail(Text(item, "range") is { Length: > 0 } range ? range : "No events yet"));
            details.Children.Add(Wrapped(Caption($"{Amount(item.GetProperty("count").GetInt32(), "event")}   ·   {Amount(item.GetProperty("lanes").GetInt32(), "lane")}")));
            details.Children.Add(RustyUi.Toolbar(open, rename, duplicate, remove));
        }
        list.SelectionChanged += (_, _) => Select();
        Select();
        var selected = Card(details);
        selected.VerticalAlignment = VerticalAlignment.Top;
        libraryPage.Children.Add(RustyUi.Pair(Card(Stack(columns, list)), selected, 740, 1.55));
        libraryPage.Children.Add(Card(Stack(Heading("Local storage"),
            Detail("Changes save automatically without encryption. Undo keeps up to 32 changes in this session."),
            Wrapped(Caption("Library limits: 64 timelines, 5,000 events and 3 MiB of event text.")),
            RustyUi.Toolbar(Jump("Back up or export", 3), ActionButton("Reload saved copy", Reload)))));
    }

    private async Task<bool> Prompt(string heading, StackPanel body, string accept, Func<object> read,
        bool singleLine = false, bool keepView = false)
    {
        CheckEditable();
        string original = JsonSerializer.Serialize(read());
        var error = Detail("");
        error.Visibility = Visibility.Collapsed;
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = heading,
            Content = new ScrollViewer { Content = Stack(error, body), MaxHeight = 450 },
            PrimaryButtonText = accept, CloseButtonText = "Cancel",
            DefaultButton = singleLine ? ContentDialogButton.Primary : ContentDialogButton.None
        };
        bool viaKeyboard = false;
        var shortcut = new KeyboardAccelerator { Key = VirtualKey.Enter, Modifiers = VirtualKeyModifiers.Control };
        shortcut.Invoked += (_, args) =>
        {
            args.Handled = true;
            viaKeyboard = true;
            dialog.Hide();
        };
        dialog.KeyboardAccelerators.Add(shortcut);
        hostDialog = drafting = true;
        JsonElement updated = default;
        try
        {
            while (true)
            {
                viaKeyboard = false;
                if (await dialog.ShowAsync() != ContentDialogResult.Primary && !viaKeyboard)
                {
                    if (JsonSerializer.Serialize(read()) == original) break;
                    hostDialog = false;
                    if (await ConfirmAsync("Discard this draft?", "Changes in this editor have not been saved.", "Discard draft")) break;
                    hostDialog = true;
                    continue;
                }
                try { updated = await Send(read()); break; }
                catch (PreviewException ex) when (!ex.Disconnected) { error.Text = ex.Message; }
                catch (InvalidDataException ex) { error.Text = ex.Message; }
                error.Visibility = Visibility.Visible;
            }
        }
        finally { hostDialog = drafting = false; }
        if (updated.ValueKind != JsonValueKind.Object) return false;
        await Display(updated, keepView);
        return true;
    }

    private async Task NameTimeline(int? index)
    {
        CheckEditable();
        var name = new TextBox { Header = "Unique name", PlaceholderText = "Project, trip or history", Text = index is int i ? Text(Timelines[i], "name") : "" };
        var revision = Revision;
        if (await Prompt(index == null ? "New timeline" : "Rename timeline", Stack(name, Caption("Up to 64 characters.")),
            index == null ? "Create" : "Rename", () => new { op = index == null ? "new" : "rename", revision, name = name.Text, index },
            singleLine: true, keepView: index.HasValue)
            && index == null) GoTo(0);
    }

    private Task RenameLane(string from)
    {
        var name = new TextBox { Header = "New lane name", Text = from };
        var merge = new CheckBox { Content = "Merge these lanes", Visibility = Visibility.Collapsed };
        var impact = Detail("");
        var counts = Entries.EnumerateArray().GroupBy(e => Text(e, "lane")).ToDictionary(g => g.Key, g => g.Count());
        void Describe()
        {
            string target = name.Text.Trim();
            int count = counts[from];
            bool collision = target != from && counts.ContainsKey(target);
            merge.IsChecked = false;
            merge.Visibility = ShowIf(collision);
            impact.Text = collision
                ? $"Merge all {count} events into “{target}”, which already has {counts[target]}. This also affects hidden events."
                : $"Rename the lane for all {count} events, including those hidden by filters. Up to 36 characters.";
        }
        name.TextChanged += (_, _) => Describe();
        Describe();
        var revision = Revision;
        return Prompt($"Rename “{from}”", Stack(name, impact, merge),
            "Apply", () => new { op = "lane", revision, from, name = name.Text, confirmed = merge.IsChecked == true }, singleLine: true);
    }

    private static bool ParseDay(string text, out DateOnly day) =>
        DateOnly.TryParseExact(text.Trim(), "yyyy-MM-dd", CultureInfo.InvariantCulture, DateTimeStyles.None, out day);

    private static string SpanLength(DateOnly first, DateOnly last) => Amount(last.DayNumber - first.DayNumber + 1, "day");

    private static FrameworkElement DateEntry(TextBox field)
    {
        // Keep conversion to UTC in range even at Gregorian year boundaries.
        static DateTimeOffset LocalDate(DateOnly day) =>
            new(day.ToDateTime(new TimeOnly(day == DateOnly.MaxValue ? 9 : 14, 0)));
        field.MaxLength = 10;
        var picker = new CalendarDatePicker
        {
            PlaceholderText = "Pick a date", VerticalAlignment = VerticalAlignment.Bottom,
            HorizontalAlignment = HorizontalAlignment.Stretch, MinWidth = 0,
            CalendarIdentifier = CalendarIdentifiers.Gregorian,
            MinDate = LocalDate(DateOnly.MinValue), MaxDate = LocalDate(DateOnly.MaxValue)
        };
        AutomationProperties.SetName(picker, $"Calendar for {field.Header}");
        bool syncing = false;
        void Sync()
        {
            if (syncing) return;
            syncing = true;
            try { picker.Date = ParseDay(field.Text, out var day) ? LocalDate(day) : null; }
            finally { syncing = false; }
        }
        field.TextChanged += (_, _) => Sync();
        Sync();
        picker.DateChanged += (_, args) =>
        {
            if (!syncing && args.NewDate is DateTimeOffset date) field.Text = Iso(DateOnly.FromDateTime(date.Date));
        };
        var today = new Button { Content = "Today", VerticalAlignment = VerticalAlignment.Bottom };
        AutomationProperties.SetName(today, $"Set {field.Header} to today");
        today.Click += (_, _) => field.Text = Iso(DateOnly.FromDateTime(DateTime.Today));
        var shortcuts = Row(new Border(), picker, today);
        shortcuts.VerticalAlignment = VerticalAlignment.Bottom;
        return RustyUi.Pair(field, shortcuts, 385, .75);
    }

    private async Task EventDialog(int? index = null, bool duplicate = false, string? date = null, string? lane = null)
    {
        CheckEditable();
        if (!HasTimeline) { await NameTimeline(null); return; }
        var revision = Revision;
        string Field(string key, string fallback = "") => index is int i ? Text(Entries[i], key) : fallback;
        var title = new TextBox { Header = "Event title", PlaceholderText = "What happened?", Text = Field("title") };
        var kind = Choice("Type", ["Milestone", "Span"], Field("end").Length == 0 ? 0 : 1);
        var lanes = Lanes;
        var destination = new AutoSuggestBox { Header = "Lane", PlaceholderText = "Choose or type a lane",
            Text = Field("lane", lane ?? filters.Lane ?? "General"), ItemsSource = lanes };
        destination.TextChanged += (_, args) =>
        {
            if (args.Reason == AutoSuggestionBoxTextChangeReason.UserInput)
                destination.ItemsSource = lanes.Where(n => n.Contains(destination.Text, StringComparison.CurrentCultureIgnoreCase)).ToArray();
        };
        destination.SuggestionChosen += (_, args) => destination.Text = args.SelectedItem.ToString() ?? "";
        destination.GotFocus += (_, _) =>
        {
            if (lanes.Length > 0) { destination.ItemsSource = lanes; destination.IsSuggestionListOpen = true; }
        };
        var start = new TextBox { Header = "Start · YYYY-MM-DD", Text = Field("start", date ?? Iso(DateOnly.FromDateTime(DateTime.Today))) };
        var end = new TextBox { Header = "End · inclusive", Text = Field("end") };
        var endDate = DateEntry(end);
        var spanInfo = Detail("");
        void Duration()
        {
            if (!ParseDay(start.Text, out var from)) { spanInfo.Text = "Enter a date in YYYY-MM-DD format."; return; }
            if (kind.SelectedIndex == 0) { spanInfo.Text = $"Milestone   ·   {from.DayOfWeek}"; return; }
            if (!ParseDay(end.Text, out var to) || to < from) { spanInfo.Text = "Enter an end date on or after the start."; return; }
            spanInfo.Text = $"{SpanLength(from, to)}, inclusive";
        }
        void UpdateEnd()
        {
            endDate.Visibility = ShowIf(kind.SelectedIndex == 1);
            if (kind.SelectedIndex == 1 && (end.Text.Length == 0 ||
                ParseDay(start.Text, out var from) && ParseDay(end.Text, out var to) && to < from)) end.Text = start.Text;
            Duration();
        }
        kind.SelectionChanged += (_, _) => UpdateEnd();
        start.TextChanged += (_, _) => Duration();
        end.TextChanged += (_, _) => Duration();
        UpdateEnd();
        string original = Field("notes");
        var notes = new TextBox { Header = "Notes", AcceptsReturn = true, Text = original, TextWrapping = TextWrapping.Wrap,
            Height = 94, PlaceholderText = "Details, context or references…" };
        string initial = notes.Text;
        string Notes() => notes.Text == initial ? original : notes.Text.Replace("\r\n", "\n").Replace('\r', '\n');
        void Count() => notes.Header = $"Notes   ·   {Notes().EnumerateRunes().Count():N0} / 2,400";
        notes.TextChanged += (_, _) => Count();
        Count();
        var editor = Stack(title, RustyUi.Pair(kind, destination, 315, .74), DateEntry(start), endDate, spanInfo, notes,
            Wrapped(Caption("Ctrl+Enter saves. Use up to 120 characters for the title and 36 for the lane.")));
        await Prompt(duplicate ? "Duplicate event" : index.HasValue ? "Edit event" : "New event", editor, "Save event",
            () => new { op = "put", revision, index = duplicate ? null : index, title = title.Text, lane = destination.Text,
                start = start.Text, end = kind.SelectedIndex == 1 ? end.Text : null, notes = Notes() });
    }
}
