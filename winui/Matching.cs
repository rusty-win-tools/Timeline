using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using VirtualKey = Windows.System.VirtualKey;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record Filters(string Query = "", string? Lane = null, int Kind = 0);
    private sealed record FilterBar(TextBox Search, ComboBox Lane, ComboBox Type, Button Clear, Button Rename,
        Button Previous, Button Next, TextBlock Count, StackPanel Results);

    private Filters filters = new();
    private Filters? pendingFilters;
    private FilterBar? timelineBar, eventsBar;
    private DispatcherQueueTimer? filterTimer;
    private bool syncingFilters;
    private string[] filterLanes = [];

    private void InitFilters()
    {
        var timer = filterTimer = Root.DispatcherQueue.CreateTimer();
        timer.Interval = TimeSpan.FromMilliseconds(200);
        timer.IsRepeating = false;
        timer.Tick += async (_, _) =>
        {
            if (pendingFilters == null || hostClosing) return;
            if (!CanInteract) { timer.Start(); return; }
            await GuardAsync(ApplyFilters);
        };
    }

    private Task ApplyFilters()
    {
        if (!CanInteract) { filterTimer?.Start(); return Task.CompletedTask; }
        filterTimer?.Stop();
        var next = pendingFilters ?? filters;
        pendingFilters = null;
        return ShowView(next);
    }

    private FilterBar CreateBar(StackPanel page)
    {
        Status(page);
        var search = new TextBox { Header = "Search events  ·  Ctrl+F", PlaceholderText = "Title, date, notes or lane", MaxLength = 2400 };
        var lane = Choice("Lane", ["All lanes", .. filterLanes]);
        var type = Choice("Type", ["All types", "Milestones", "Spans"]);
        var previous = ActionButton("Previous", () => MoveMatch(-1));
        var next = ActionButton("Next", () => MoveMatch(1));
        AutomationProperties.SetName(previous, "Previous matching event");
        AutomationProperties.SetName(next, "Next matching event");
        ToolTipService.SetToolTip(previous, "Previous match (Shift+F3)");
        ToolTipService.SetToolTip(next, "Next match (F3)");
        var count = Wrapped(Caption(""));
        count.VerticalAlignment = VerticalAlignment.Center;
        var rename = ActionButton("Rename lane", () => filters.Lane is string current ? RenameLane(current) : Task.CompletedTask);
        var clear = ActionButton("Clear filters", async () =>
        {
            pendingFilters = new();
            SyncFilters();
            await ApplyFilters();
        });
        var results = Stack();
        var bar = new FilterBar(search, lane, type, clear, rename, previous, next, count, results);
        void Changed()
        {
            if (syncingFilters || (bar != timelineBar && bar != eventsBar) || lane.SelectedIndex < 0 || type.SelectedIndex < 0) return;
            var requested = new Filters(search.Text, lane.SelectedIndex == 0 ? null : filterLanes[lane.SelectedIndex - 1], type.SelectedIndex);
            if (requested == (pendingFilters ?? filters) && !busy) return;
            pendingFilters = requested;
            SyncFilters();
            filterTimer?.Stop();
            filterTimer?.Start();
        }
        search.TextChanged += (_, _) => Changed();
        type.SelectionChanged += (_, _) => Changed();
        lane.SelectionChanged += (_, _) => Changed();
        search.KeyDown += async (_, args) =>
        {
            if (args.Key != VirtualKey.Enter || !CanInteract) return;
            args.Handled = true;
            await GuardAsync(ApplyFilters);
        };
        var fields = RustyUi.Pair(search, RustyUi.Pair(lane, type, 300, 1.28), 595, .9);
        var actions = RustyUi.Toolbar(clear, rename, previous, next);
        actions.HorizontalAlignment = HorizontalAlignment.Right;
        page.Children.Add(Stack(fields, RustyUi.Pair(count, actions, 620, .55)));
        page.Children.Add(results);
        return bar;
    }

    private void SyncFilters()
    {
        var draft = pendingFilters ?? filters;
        int position = selection is int id ? Array.IndexOf(matches, id) : -1;
        string totals = $"{matches.Length:N0} of {Amount(plottedEvents.Length, "event")}";
        syncingFilters = true;
        try
        {
            foreach (var bar in new[] { timelineBar, eventsBar })
            {
                if (bar == null) continue;
                if (bar.Search.Text != draft.Query) bar.Search.Text = draft.Query;
                bar.Lane.SelectedIndex = draft.Lane == null ? 0 : Array.IndexOf(filterLanes, draft.Lane) + 1;
                bar.Type.SelectedIndex = draft.Kind;
                bar.Previous.IsEnabled = bar.Next.IsEnabled = pendingFilters == null && matches.Length > 0;
                bar.Clear.Visibility = ShowIf(draft.Query.Length > 0 || draft.Lane != null || draft.Kind != 0);
                bar.Rename.Visibility = ShowIf(filters.Lane != null && pendingFilters == null && !Reviewing);
                bar.Count.Text = pendingFilters != null ? "Filtering…" : position < 0 ? totals : $"Match {position + 1:N0}   ·   {totals}";
            }
        }
        finally { syncingFilters = false; }
    }

    private Task MoveMatch(int delta)
    {
        if (!CanInteract || matches.Length == 0 || pendingFilters != null) return Task.CompletedTask;
        int at = selection is int id ? Array.IndexOf(matches, id) : -1;
        int index = at < 0 ? (delta < 0 ? matches.Length - 1 : 0) : (at + delta + matches.Length) % matches.Length;
        return ShowView(filters, days: DaysVisible, focus: matches[index]);
    }
}
