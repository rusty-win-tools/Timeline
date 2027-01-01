using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private int plotGeneration;
    private int? revealOnChart;
    private bool syncingSelection;
    private int[] matches = [];
    private JsonElement[] tracks = [], plottedEvents = [];
    private ListView? eventList;
    private ContentControl? eventDetails;
    private StackPanel? chartControls => timelineBar?.Results;
    private ScrollViewer? laneScroll;
    private const int EventPageSize = 40;
    private const double Gutter = 115, RowHeight = 50, ChartPadding = 12;
    private bool HasChart => chart.ValueKind == JsonValueKind.Object;
    private int CenterDay => chart.GetProperty("center").GetInt32();
    private int DaysVisible => chart.GetProperty("days").GetInt32();
    private double EventListHeight => Math.Clamp(PageSurface.ActualHeight - 270, 175, 640);
    private double PlotWidth => Math.Clamp(Math.Floor((PageSurface.ActualWidth > 0 ? PageSurface.ActualWidth : 800)
        - Gutter - 2 * ChartPadding - 20), 280, 4096);
    private static string Day(int day) => Iso(DateOnly.FromDayNumber(day - 1));

    private void ResetViews()
    {
        filterTimer?.Stop();
        pendingFilters = null;
        timelineBar = eventsBar = null;
        eventList = null;
        eventDetails = null;
        revealOnChart = null;
        laneScroll = null;
        tracks = plottedEvents = [];
        matches = [];
        plotGeneration++;
    }

    private async Task ShowTimeline()
    {
        if (!Ready) { await LoadLibrary(); return; }
        if (!busy && HasChart && revealOnChart is int id)
            await ShowView(filters, days: DaysVisible, focus: id);
    }

    private void EnableChartResize()
    {
        var resize = Root.DispatcherQueue.CreateTimer();
        resize.Interval = TimeSpan.FromMilliseconds(180);
        resize.IsRepeating = false;
        PageSurface.SizeChanged += (_, _) =>
        {
            if (HasChart) { resize.Stop(); resize.Start(); }
        };
        Root.ActualThemeChanged += (_, _) =>
        {
            if (HasChart && chartControls != null) DrawChart(laneScroll?.VerticalOffset ?? 0);
        };
        resize.Tick += async (_, _) =>
        {
            if (!CanInteract || !HasChart || chartControls == null) return;
            if (eventList != null) eventList.MaxHeight = EventListHeight;
            if (Math.Abs(PlotWidth - chart.GetProperty("width").GetDouble()) > 2)
                await GuardAsync(() => ShowView(filters, CenterDay, DaysVisible));
            else if (laneScroll != null) laneScroll.MaxHeight = LaneHeight;
        };
    }

    private Task ShiftView(string kind, double fraction, double factor = 1) =>
        ShowView(filters, CenterDay, DaysVisible, new { kind, fraction, factor });

    private async Task ShowView(Filters next, int? center = null, int? days = null, object? motion = null, int? focus = null)
    {
        double scrollTop = laneScroll?.VerticalOffset ?? 0;
        chart = await Send(new { op = "chart", revision = Revision, query = next.Query, lane = next.Lane,
            kind = next.Kind, center, days, motion, focus, width = PlotWidth }, false);
        if (chart.GetProperty("cleared").GetBoolean()) next = new();
        tracks = chart.GetProperty("tracks").EnumerateArray().ToArray();
        bool initialize = timelineBar == null || eventsBar == null;
        bool refresh = initialize || filters != next;
        if (initialize)
        {
            plottedEvents = Entries.EnumerateArray().ToArray();
            filterLanes = Lanes;
            timelineBar = CreateBar(chartPage);
            eventsBar = CreateBar(eventsPage);
        }
        if (refresh)
        {
            filters = next;
            matches = chart.GetProperty("matches").EnumerateArray().Select(i => i.GetInt32()).ToArray();
            if (!initialize || selection is int id && !matches.Contains(id)) selection = null;
            RenderEvents();
        }
        if (focus is int focused) selection = focused;
        if (refresh || focus != null)
        {
            revealOnChart = null;
            SyncSelection();
            RenderChart();
        }
        else
        {
            SyncFilters();
            DrawChart(scrollTop);
        }
    }

    private async Task FocusEvent(int id)
    {
        await ShowView(filters, days: hostIndex == 0 ? 14 : DaysVisible, focus: id);
        GoTo(0);
    }

    private Border EventDetails(int id, bool onChart)
    {
        var item = Entries[id];
        string title = Text(item, "title");
        var edit = ActionButton("Edit", () => EventDialog(id), true);
        var duplicate = ActionButton("Duplicate", () => EventDialog(id, true));
        var remove = ActionButton("Delete", () => RemoveEvent(id));
        edit.IsEnabled = duplicate.IsEnabled = remove.IsEnabled = !Reviewing;
        var actions = RustyUi.Toolbar(edit, ActionButton(onChart ? "Focus date" : "Show on timeline", () => FocusEvent(id)),
            duplicate, remove);
        actions.VerticalAlignment = VerticalAlignment.Center;
        var identity = Stack(Wrapped(Heading(title)), TwoLines(Detail(Text(item, "dates")),
            Wrapped(Caption($"{Text(item, "duration")}   ·   {Text(item, "lane")}"))));
        var info = Stack(RustyUi.Pair(identity, actions, 685, .9));
        if (Text(item, "notes").Length != 0)
        {
            var notes = Detail(Text(item, "notes"));
            notes.IsTextSelectionEnabled = true;
            info.Children.Add(new ScrollViewer { Content = notes, MaxHeight = 130 });
        }
        return Card(info);
    }

    private void SyncSelection()
    {
        SyncFilters();
        if (eventList == null || eventDetails == null) return;
        int at = selection is int id ? Array.IndexOf(matches, id) : -1;
        syncingSelection = true;
        try
        {
            eventList.SelectedIndex = at;
            if (at >= 0) eventList.ScrollIntoView(eventList.Items[at]);
            eventDetails.Content = at >= 0 ? EventDetails(matches[at], false) :
                RustyUi.Empty("\uE8FD", "Select an event", "Review dates and notes, edit the entry or find it on the timeline.");
        }
        finally { syncingSelection = false; }
    }

    private static Border NoMatches() => RustyUi.Empty("\uE721", "No matching events",
        "Change the search, lane or event type. Clear filters to see the entire history.");

    private static (StackPanel Table, ListView List) EventTable(JsonElement[] entries, double height, string description)
    {
        static Grid Columns(FrameworkElement name, FrameworkElement dates, FrameworkElement length) =>
            RustyUi.Cells((name, 2.1), (dates, 1), (length, 1.1));
        var head = TableHead(Columns(RustyUi.Cell("Event / lane", muted: true),
            RustyUi.Cell("Start / end", true, true), RustyUi.Cell("Duration", true, true)));
        var list = new ListView
        {
            ItemContainerStyle = StyleFor("ResultItem"), MaxHeight = height, SelectionMode = ListViewSelectionMode.Single,
            ItemsSource = Enumerable.Range(0, entries.Length).Cast<object>().ToArray()
        };
        AutomationProperties.SetName(list, description);
        // Only materialize cells and notes for realized rows, including when containers are recycled.
        list.ContainerContentChanging += (_, args) =>
        {
            if (args.InRecycleQueue || args.ItemIndex < 0 || args.ItemIndex >= entries.Length) return;
            var entry = entries[args.ItemIndex];
            string start = Text(entry, "start"), end = Text(entry, "end"), lane = Text(entry, "lane"), title = Text(entry, "title");
            string length = entry.TryGetProperty("duration", out var duration) ? duration.ToString()
                : ParseDay(start, out var from) && ParseDay(end, out var to) ? SpanLength(from, to) : "Milestone";
            var name = TwoLines(RustyUi.Cell($"{(end.Length == 0 ? "◆" : "▬")}   {title}"), RustyUi.Cell(lane, muted: true));
            var first = RustyUi.Cell(start, true);
            FrameworkElement dates = end.Length == 0 ? first : TwoLines(first, RustyUi.Cell(end, true, true));
            var row = args.ItemContainer;
            row.Content = Columns(name, dates, RustyUi.Cell(length, true));
            string summary = $"{title}   ·   {lane}\n{start}{(end.Length > 0 ? $" – {end}" : "")}   ·   {length}";
            AutomationProperties.SetName(row, summary);
            ToolTipService.SetToolTip(row, new TextBlock
            {
                Text = $"{summary}\n{Text(entry, "notes")}".TrimEnd(),
                MaxWidth = 340, MaxLines = 8, TextWrapping = TextWrapping.Wrap
            });
            args.Handled = true;
        };
        return (Stack(head, list), list);
    }

    private void RenderEvents()
    {
        if (eventsBar == null) return;
        var body = eventsBar.Results;
        eventList = null;
        eventDetails = null;
        body.Children.Clear();
        if (matches.Length == 0) { body.Children.Add(NoMatches()); return; }
        var (table, list) = EventTable(matches.Select(id => plottedEvents[id]).ToArray(), EventListHeight,
            "Matching events in date order. Press Enter to edit or F3 for the next match.");
        eventList = list;
        eventDetails = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalAlignment = VerticalAlignment.Top };
        list.Loaded += (_, _) =>
        {
            if (list == eventList && list.SelectedIndex >= 0) list.ScrollIntoView(list.SelectedItem);
        };
        list.SelectionChanged += (_, _) =>
        {
            if (list != eventList || list.SelectedIndex < 0 || syncingSelection) return;
            revealOnChart = selection = matches[list.SelectedIndex];
            SyncSelection();
        };
        list.DoubleTapped += async (_, args) =>
        {
            if (list != eventList || !CanInteract || list.SelectedIndex < 0) return;
            for (var element = args.OriginalSource as DependencyObject; element != null && element != list; element = VisualTreeHelper.GetParent(element))
            {
                if (element is not ListViewItem row) continue;
                int index = list.IndexFromContainer(row);
                if (index < 0 || index >= matches.Length) return;
                args.Handled = true;
                await GuardAsync(() => EventDialog(matches[index]));
                return;
            }
        };
        table.Children.Add(Wrapped(Caption("Date order   ·   Double-click to edit   ·   F3 / Shift+F3 moves between matches")));
        body.Children.Add(RustyUi.Pair(Card(table), eventDetails, 770, 1.65));
    }

    private Panel Pager(int start, int total, int size, string name, Action<int> show)
    {
        var previous = ActionButton("Previous", () => { show(start - size); return Task.CompletedTask; });
        var next = ActionButton("Next", () => { show(start + size); return Task.CompletedTask; });
        previous.IsEnabled = start > 0;
        next.IsEnabled = start + size < total;
        var range = Caption($"{start + 1:N0}–{Math.Min(total, start + size):N0} of {total:N0} {name}");
        range.Margin = new Thickness(0, 7, 0, 0);
        return RustyUi.Toolbar(previous, next, range);
    }

    private async Task GoToDate()
    {
        var date = new TextBox { Header = "YYYY-MM-DD", Text = Day(CenterDay) };
        var error = Detail("");
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme,
            Title = "Go to date", Content = Stack(DateEntry(date), error),
            PrimaryButtonText = "Go", CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Primary };
        hostDialog = drafting = true;
        try
        {
            while (await dialog.ShowAsync() == ContentDialogResult.Primary)
            {
                if (ParseDay(date.Text, out var target))
                {
                    await ShowView(filters, target.DayNumber + 1, DaysVisible);
                    return;
                }
                error.Text = "Use a date in YYYY-MM-DD format.";
            }
        }
        finally { hostDialog = drafting = false; }
    }

    private void RenderChart()
    {
        double top = 0;
        if (selection is int id)
        {
            int row = Array.FindIndex(tracks, track => track.GetProperty("bars").EnumerateArray().Any(mark => mark.GetProperty("index").GetInt32() == id));
            top = Math.Max(0, row * RowHeight - LaneHeight / 2 + RowHeight / 2);
        }
        DrawChart(top);
    }

    private void DrawChart(double top)
    {
        if (chartControls == null) return;
        plotGeneration++;
        laneScroll = null;
        chartControls.Children.Clear();
        if (matches.Length == 0) { chartControls.Children.Add(NoMatches()); return; }
        int first = chart.GetProperty("first").GetInt32(), days = DaysVisible, middle = CenterDay;
        int[] sizes = [7, 31, 92, 365, 3653, 36525];
        var scale = new ComboBox { PlaceholderText = days < 730 ? $"{days:N0} days" : $"{days / 365.2425:N1} years", Width = 126,
            ItemsSource = new[] { "Week", "Month", "Quarter", "Year", "Decade", "Century" }, SelectedIndex = Array.IndexOf(sizes, days) };
        AutomationProperties.SetName(scale, "Visible time scale");
        scale.SelectionChanged += async (_, _) =>
        {
            if (CanInteract && scale.SelectedIndex >= 0) await GuardAsync(() => ShowView(filters, middle, sizes[scale.SelectedIndex]));
        };
        Button Move(string glyph, string description, int center, int length, bool enabled)
        {
            var command = IconButton(glyph, description);
            command.IsEnabled = enabled;
            command.Click += async (_, _) =>
            {
                if (CanInteract) await GuardAsync(() => ShowView(filters, center, length));
            };
            return command;
        }
        int last = first + days - 1, maxDay = DateOnly.MaxValue.DayNumber + 1;
        var range = TwoLines(Wrapped(Heading($"{Day(first)} – {Day(last)}")),
            Wrapped(Caption($"{chart.GetProperty("visible").GetInt32():N0} in view   ·   Drag to pan   ·   Wheel over ruler to zoom")));
        var fit = ActionButton("Fit", () => ShowView(filters));
        ToolTipService.SetToolTip(fit, "Fit all matches (Home)");
        var jump = ActionButton("Go to date", GoToDate);
        ToolTipService.SetToolTip(jump, "Go to a date (Ctrl+G)");
        var controls = RustyUi.Toolbar(
            Move("\uE76B", "Earlier (Left)", middle - days / 2, days, first > 1),
            Move("\uE76C", "Later (Right)", middle + days / 2, days, last < maxDay),
            Move("\uE71F", "Zoom out (−)", middle, days * 2, days < maxDay), scale,
            Move("\uE8A3", "Zoom in (+)", middle, days / 2, days > 7),
            ActionButton("Today", () => ShowView(filters, DateOnly.FromDateTime(DateTime.Today).DayNumber + 1, days)),
            fit, jump);
        controls.VerticalAlignment = VerticalAlignment.Center;
        controls.HorizontalAlignment = HorizontalAlignment.Right;
        var detailHost = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch };
        var plot = Plot(first, days, top, id =>
        {
            selection = id;
            detailHost.Content = EventDetails(id, true);
            SyncSelection();
        });
        var workspace = Card(Stack(RustyUi.Pair(range, controls, 870, .6), plot));
        workspace.Padding = new Thickness(ChartPadding, 10, ChartPadding, 8);
        chartControls.Children.Add(workspace);
        if (selection is int selected) detailHost.Content = EventDetails(selected, true);
        chartControls.Children.Add(detailHost);
    }
}
