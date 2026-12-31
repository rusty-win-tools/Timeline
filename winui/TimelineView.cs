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
    private const double Gutter = 115, RowHeight = 50;
    private bool HasChart => chart.ValueKind == JsonValueKind.Object;
    private int CenterDay => chart.GetProperty("center").GetInt32();
    private int DaysVisible => chart.GetProperty("days").GetInt32();
    private double EventListHeight => Math.Clamp(PageSurface.ActualHeight - 320, 175, 520);
    private double PlotWidth => Math.Clamp(Math.Floor((PageSurface.ActualWidth > 0 ? PageSurface.ActualWidth : 800) - Gutter - 20), 280, 4096);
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
        var remove = ActionButton("Delete", () => RemoveEvent(id));
        var actions = Bar(edit, ActionButton("Duplicate", () => EventDialog(id, true)), remove,
            ActionButton(onChart ? "Focus date" : "Show on timeline", () => FocusEvent(id)));
        var heading = Heading(title);
        heading.TextWrapping = TextWrapping.Wrap;
        var info = Stack(heading, Detail($"{Text(item, "dates")}   ·   {Text(item, "duration")}   ·   {Text(item, "lane")}"), actions);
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
            eventDetails.Content = at >= 0 ? EventDetails(matches[at], false) : null;
        }
        finally { syncingSelection = false; }
    }

    private static Border NoMatches() => Card(Stack(Heading("No matching events"), Detail("Try different terms, lane or event type, or clear filters.")));

    private void RenderEvents()
    {
        if (eventsBar == null) return;
        var body = eventsBar.Results;
        eventList = null;
        eventDetails = null;
        body.Children.Clear();
        if (matches.Length == 0) { body.Children.Add(NoMatches()); return; }
        var labels = matches.Select(id =>
        {
            var item = plottedEvents[id];
            string glyph = item.GetProperty("end").ValueKind == JsonValueKind.Null ? "◆" : "▬";
            return $"{glyph}   {Text(item, "title")}\n{Text(item, "dates")}   ·   {Text(item, "lane")}   ·   {Text(item, "duration")}";
        }).ToArray();
        var list = eventList = new ListView { MaxHeight = EventListHeight, SelectionMode = ListViewSelectionMode.Single, ItemsSource = labels };
        AutomationProperties.SetName(list, "Matching events in date order. Press Enter to edit or F3 for the next match.");
        eventDetails = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch };
        list.ContainerContentChanging += (_, args) =>
        {
            if (list != eventList || args.InRecycleQueue || args.ItemIndex < 0 || args.ItemIndex >= matches.Length) return;
            var item = plottedEvents[matches[args.ItemIndex]];
            ToolTipService.SetToolTip(args.ItemContainer, new TextBlock
            {
                Text = $"{labels[args.ItemIndex]}\n{Text(item, "notes")}".TrimEnd(),
                MaxWidth = 340, MaxLines = 8, TextWrapping = TextWrapping.Wrap
            });
        };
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
        body.Children.Add(Caption("Date order   ·   Double-click to edit   ·   F3 / Shift+F3 moves between matches"));
        body.Children.Add(list);
        body.Children.Add(eventDetails);
    }

    private StackPanel Pager(int start, int total, int size, string name, Action<int> show)
    {
        var previous = ActionButton("Previous", () => { show(start - size); return Task.CompletedTask; });
        var next = ActionButton("Next", () => { show(start + size); return Task.CompletedTask; });
        previous.IsEnabled = start > 0;
        next.IsEnabled = start + size < total;
        return Bar(previous, next, Caption($"{start + 1}–{Math.Min(total, start + size)} of {total} {name}"));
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
        Button Move(string glyph, string description, int center, int length)
        {
            var command = ActionButton(glyph, () => ShowView(filters, center, length));
            AutomationProperties.SetName(command, description);
            ToolTipService.SetToolTip(command, description);
            return command;
        }
        chartControls.Children.Add(Bar(Move("‹", "Earlier", middle - days / 2, days), Move("›", "Later", middle + days / 2, days),
            Move("−", "Zoom out", middle, days * 2), scale, Move("+", "Zoom in", middle, days / 2),
            ActionButton("Today", () => ShowView(filters, DateOnly.FromDateTime(DateTime.Today).DayNumber + 1, days)),
            ActionButton("Fit", () => ShowView(filters)), ActionButton("Go to date", GoToDate)));
        chartControls.Children.Add(Caption($"{Day(first)} – {Day(first + days - 1)}   ·   {Text(chart, "visible")} in view   ·   Drag to pan   ·   Wheel over ruler to zoom"));
        var detailHost = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch };
        chartControls.Children.Add(Plot(first, days, top, id =>
        {
            selection = id;
            detailHost.Content = EventDetails(id, true);
            SyncSelection();
        }));
        if (selection is int selected) detailHost.Content = EventDetails(selected, true);
        chartControls.Children.Add(detailHost);
    }
}
