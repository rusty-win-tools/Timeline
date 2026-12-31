using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.System;
using Windows.UI.Core;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private bool CanInteract => Ready && !busy && !drafting && !hostDialog && !hostClosing && !hostCheckingClose;

    private void EnableTimelineKeys()
    {
        void Command(VirtualKey key, Func<Task> action, VirtualKeyModifiers modifiers = VirtualKeyModifiers.Control) =>
            AddAccelerator(key, modifiers, async () => { if (CanInteract) await GuardAsync(action); });
        Command(VirtualKey.N, () => hostIndex == 2 || !HasTimeline ? NameTimeline(null) : EventDialog());
        Command(VirtualKey.N, () => NameTimeline(null), VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift);
        Command(VirtualKey.O, Inspect);
        Command(VirtualKey.F3, () => hostIndex <= 1 ? MoveMatch(1) : Task.CompletedTask, VirtualKeyModifiers.None);
        Command(VirtualKey.F3, () => hostIndex <= 1 ? MoveMatch(-1) : Task.CompletedTask, VirtualKeyModifiers.Shift);
        Command(VirtualKey.G, async () =>
        {
            if (!HasChart || matches.Length == 0) { Notify("Add an event or clear the filters first."); return; }
            revealOnChart = null;
            GoTo(0);
            await GoToDate();
        });
        AddAccelerator(VirtualKey.F, VirtualKeyModifiers.Control, () =>
        {
            if (!CanInteract || !HasChart) return;
            if (hostIndex > 1) GoTo(1);
            var search = (hostIndex == 1 ? eventsBar : timelineBar)?.Search;
            search?.Focus(FocusState.Keyboard);
            search?.SelectAll();
            search?.StartBringIntoView();
        });
        Root.PreviewKeyDown += TimelineKey;
    }

    private async void TimelineKey(object sender, KeyRoutedEventArgs args)
    {
        if (!CanInteract || args.Handled) return;
        static bool Down(VirtualKey key) =>
            (InputKeyboardSource.GetKeyStateForCurrentThread(key) & CoreVirtualKeyStates.Down) != 0;
        if (Down(VirtualKey.Menu)) return;
        bool button = false;
        for (var element = args.OriginalSource as DependencyObject; element != null; element = VisualTreeHelper.GetParent(element))
        {
            if (element is TextBox or ComboBox or AutoSuggestBox or NavigationViewItem) return;
            if (element is Button) button = true;
        }
        if (Down(VirtualKey.Control))
        {
            if (Reviewing || Down(VirtualKey.Shift) || args.Key is not (VirtualKey.Z or VirtualKey.Y)) return;
            string operation = args.Key == VirtualKey.Z ? "undo" : "redo";
            args.Handled = true;
            if (library.GetProperty("can_" + operation).GetBoolean())
                await GuardAsync(() => Change(new { op = operation, revision = Revision }));
            return;
        }
        if (hostIndex > 1 || !HasChart || matches.Length == 0 || pendingFilters != null) return;
        Func<Task>? action = args.Key switch
        {
            VirtualKey.Delete when selection is int id => () => RemoveEvent(id),
            VirtualKey.Enter when !button && selection is int id => () => EventDialog(id),
            VirtualKey.Home when hostIndex == 0 => () => ShowView(filters),
            VirtualKey.Left when hostIndex == 0 => () => ShiftView("pan", -.5),
            VirtualKey.Right when hostIndex == 0 => () => ShiftView("pan", .5),
            VirtualKey.Subtract or (VirtualKey)0xBD when hostIndex == 0 => () => ShiftView("zoom", .5, 1.8),
            VirtualKey.Add or (VirtualKey)0xBB when hostIndex == 0 => () => ShiftView("zoom", .5, 1 / 1.8),
            _ => null
        };
        if (action == null) return;
        args.Handled = true;
        await GuardAsync(action);
    }

    private async Task RemoveEvent(int id)
    {
        CheckEditable();
        var item = Entries[id];
        var revision = Revision;
        if (await ConfirmAsync("Delete this event?",
            $"{Text(item, "title")}\n{Text(item, "dates")}   ·   {Text(item, "lane")}\n\nCtrl+Z can restore it during this session.", "Delete"))
            await Change(new { op = "delete", revision, index = id, confirmed = true });
    }
}
