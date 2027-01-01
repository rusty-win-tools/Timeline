using System.Globalization;
using System.Text.Json;
using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private double LaneHeight => Math.Clamp(PageSurface.ActualHeight - 355, 175, 640);

    private static void Put(Canvas canvas, FrameworkElement element, double x, double y)
    {
        Canvas.SetLeft(element, x);
        Canvas.SetTop(element, y);
        canvas.Children.Add(element);
    }

    private static void Line(Canvas canvas, Brush brush, double x, double y, double width, double height, double opacity = 1) =>
        Put(canvas, new Border { Width = width, Height = height, Background = brush,
            Opacity = opacity, IsHitTestVisible = false }, x, y);

    private static bool OverButton(object source)
    {
        for (var element = source as DependencyObject; element != null; element = VisualTreeHelper.GetParent(element))
            if (element is Button) return true;
        return false;
    }

    private FrameworkElement Plot(int first, int days, double top, Action<int> select)
    {
        int generation = plotGeneration;
        bool Current() => generation == plotGeneration && CanInteract && hostIndex == 0;
        double width = chart.GetProperty("width").GetDouble();
        var accent = (Brush)Application.Current.Resources["PreviewAccent"];
        bool highContrast = new Windows.UI.ViewManagement.AccessibilitySettings().HighContrast;
        Brush[] palette = highContrast ? [accent] : [accent, new SolidColorBrush(Colors.SteelBlue), new SolidColorBrush(Colors.MediumSeaGreen),
            new SolidColorBrush(Colors.MediumPurple), new SolidColorBrush(Colors.IndianRed), new SolidColorBrush(Colors.DarkCyan)];
        Canvas Surface(double height) => new()
        {
            Width = width + Gutter, Height = height, HorizontalAlignment = HorizontalAlignment.Left,
            Background = new SolidColorBrush(Colors.Transparent)
        };
        var ruler = Surface(33);
        var lanes = Surface(Math.Max(120, tracks.Length * RowHeight));
        var overview = Surface(34);
        var scroll = laneScroll = new ScrollViewer
        {
            Content = lanes, MaxHeight = LaneHeight, HorizontalContentAlignment = HorizontalAlignment.Left,
            VerticalScrollMode = ScrollMode.Enabled, HorizontalScrollMode = ScrollMode.Disabled,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled, VerticalScrollBarVisibility = ScrollBarVisibility.Auto
        };
        AutomationProperties.SetName(scroll, "Timeline lanes. Double-click a free date to add, or an event to edit.");
        Canvas Layer(Canvas surface, TranslateTransform translation)
        {
            var clip = new Canvas { Width = width, Height = surface.Height,
                Clip = new RectangleGeometry { Rect = new Rect(0, 0, width, surface.Height) } };
            var layer = new Canvas { Width = width, Height = surface.Height, RenderTransform = translation };
            Put(surface, clip, Gutter, 0);
            Put(clip, layer, 0, 0);
            return layer;
        }
        var axisShift = new TranslateTransform();
        var barsShift = new TranslateTransform();
        var axis = Layer(ruler, axisShift);
        var bars = Layer(lanes, barsShift);
        Put(ruler, Caption(DateOnly.FromDayNumber(CenterDay - 1).ToString("MMM yyyy", CultureInfo.InvariantCulture)), 6, 6);
        Line(ruler, accent, Gutter, 31, width, 1, .65);
        if (days <= 45)
            for (int i = 0; i < days; i++)
                if (DateOnly.FromDayNumber(first + i - 1).DayOfWeek is DayOfWeek.Saturday or DayOfWeek.Sunday)
                    Line(bars, accent, i * width / days, 0, width / days, lanes.Height, .06);
        foreach (var tick in chart.GetProperty("ticks").EnumerateArray())
        {
            double x = tick.GetProperty("x").GetDouble();
            var label = Caption(Text(tick, "label"));
            label.Width = 70;
            label.TextAlignment = TextAlignment.Center;
            ToolTipService.SetToolTip(label, Text(tick, "date"));
            Put(axis, label, Math.Clamp(x - 35, 0, width - 70), 5);
            Line(axis, accent, x, 25, 1, 7, .75);
            Line(bars, accent, x, 0, 1, lanes.Height, .2);
        }
        int today = DateOnly.FromDateTime(DateTime.Today).DayNumber + 1;
        if (today >= first && today < first + days)
        {
            double now = (today - first + .5) / days * width;
            Line(bars, accent, now, 0, 2, lanes.Height, .7);
            Put(axis, new Border { Width = 8, Height = 8, CornerRadius = new CornerRadius(4), Background = accent }, now - 3, 24);
        }

        const string help = "◆ Milestone   ▬ Inclusive span   ·   Double-click a date to add or an event to edit.";
        var status = Wrapped(Caption(chart.GetProperty("visible").GetInt32() == 0 ? "No events in view. Press Home to fit all matches." : help));
        string initialMessage = status.Text;
        var cursor = new Border { Width = 1, Height = lanes.Height, Background = accent, Opacity = .7,
            Visibility = Visibility.Collapsed, IsHitTestVisible = false };
        Put(lanes, cursor, 0, 0);
        var rows = new Dictionary<int, (Canvas label, Canvas content)>();
        Button? selected = null;
        void Mark(Button button)
        {
            selected?.ClearValue(Control.BorderBrushProperty);
            selected?.ClearValue(Control.BorderThicknessProperty);
            button.BorderBrush = accent;
            button.BorderThickness = new Thickness(2);
            selected = button;
        }
        void AddTrack(int index)
        {
            var track = tracks[index];
            string name = Text(track, "lane");
            bool continuation = index > 0 && Text(tracks[index - 1], "lane") == name;
            var color = palette[track.GetProperty("color").GetInt32() % palette.Length];
            var label = new Canvas { Width = Gutter, Height = RowHeight };
            var line = new Canvas { Width = width, Height = RowHeight };
            rows[index] = (label, line);
            Put(lanes, label, 0, index * RowHeight);
            Put(bars, line, 0, index * RowHeight);
            Line(label, color, 1, 7, 3, 35);
            var title = RustyUi.Cell(name);
            title.Width = Gutter - 13;
            Put(label, title, 9, 3);
            Put(label, Caption(continuation ? "Overlap" : Amount(track.GetProperty("count").GetInt32(), "event")), 9, 24);
            Line(line, accent, 0, 0, width, 1, continuation ? .08 : .24);
            foreach (var mark in track.GetProperty("bars").EnumerateArray())
            {
                int id = mark.GetProperty("index").GetInt32();
                var item = plottedEvents[id];
                var button = new Button
                {
                    Width = mark.GetProperty("width").GetDouble(), Height = 32, Padding = new Thickness(7, 0, 7, 0),
                    Content = new TextBlock { Text = Text(item, "title"), TextTrimming = TextTrimming.CharacterEllipsis }
                };
                if (selection == id) Mark(button);
                button.Click += (_, _) =>
                {
                    if (!Current()) return;
                    Mark(button);
                    select(id);
                };
                button.GotFocus += (_, _) =>
                {
                    if (button.FocusState != FocusState.Keyboard || !Current()) return;
                    Mark(button);
                    select(id);
                };
                button.AddHandler(UIElement.DoubleTappedEvent, new DoubleTappedEventHandler(async (_, args) =>
                {
                    args.Handled = true;
                    if (Current()) await GuardAsync(() => EventDialog(id));
                }), true);
                button.PreviewKeyDown += async (_, args) =>
                {
                    if (args.Key != VirtualKey.Enter || !Current()) return;
                    args.Handled = true;
                    await GuardAsync(() => EventDialog(id));
                };
                string description = $"{Text(item, "title")}   ·   {Text(item, "dates")}   ·   {Text(item, "duration")}   ·   {name}";
                AutomationProperties.SetName(button, description);
                var tooltip = Stack(Wrapped(Heading(Text(item, "title"))),
                    Wrapped(Caption($"{Text(item, "dates")}   ·   {Text(item, "duration")}   ·   {name}")), Caption("Double-click to edit"));
                tooltip.MaxWidth = 350;
                if (Text(item, "notes") is { Length: > 0 } note)
                    tooltip.Children.Add(new TextBlock { Text = note, TextWrapping = TextWrapping.Wrap, MaxLines = 4 });
                ToolTipService.SetToolTip(button, tooltip);
                Put(line, button, mark.GetProperty("left").GetDouble(), 4);
                double left = mark.GetProperty("start").GetDouble(), right = mark.GetProperty("end").GetDouble();
                if (item.GetProperty("end").ValueKind == JsonValueKind.Null)
                    Put(line, new TextBlock { Text = "◆", Foreground = color, FontSize = 13, IsHitTestVisible = false },
                        Math.Clamp(left - 6, 0, width - 13), 30);
                else Line(line, color, Math.Min(left, width - 3), 38, Math.Max(3, right - left), 4);
            }
        }
        bool restored = false;
        void Realize()
        {
            if (generation != plotGeneration || scroll.ViewportHeight <= 0) return;
            if (!restored && scroll.ExtentHeight > 0)
            {
                restored = true;
                scroll.ChangeView(null, Math.Min(top, scroll.ScrollableHeight), null, true);
            }
            int start = Math.Max(0, (int)(scroll.VerticalOffset / RowHeight) - 1);
            int end = Math.Min(tracks.Length, (int)Math.Ceiling((scroll.VerticalOffset + scroll.ViewportHeight) / RowHeight) + 1);
            foreach (int key in rows.Keys.Where(key => key < start || key >= end).ToArray())
            {
                lanes.Children.Remove(rows[key].label);
                bars.Children.Remove(rows[key].content);
                rows.Remove(key);
            }
            for (int i = start; i < end; i++) if (!rows.ContainsKey(i)) AddTrack(i);
        }
        scroll.SizeChanged += (_, _) => Realize();
        scroll.ViewChanged += (_, _) => Realize();
        void Loaded(object sender, RoutedEventArgs args)
        {
            scroll.Loaded -= Loaded;
            Realize();
        }
        scroll.Loaded += Loaded;

        var all = chart.GetProperty("overview");
        int origin = all.GetProperty("first").GetInt32(), span = all.GetProperty("days").GetInt32();
        int[] counts = all.GetProperty("bins").EnumerateArray().Select(n => n.GetInt32()).ToArray();
        double peak = Math.Max(1, counts.Max());
        Put(overview, Caption(Text(all, "earliest")), 6, 0);
        Put(overview, Caption(Text(all, "latest")), 6, 16);
        Line(overview, accent, Gutter, 16, width, 1, .24);
        for (int i = 0; i < counts.Length; i++)
        {
            if (counts[i] == 0) continue;
            double height = 6 + 19 * Math.Sqrt(counts[i] / peak);
            Line(overview, accent, Gutter + i * width / counts.Length, 16 - height / 2, 2, height, .8);
        }
        double leftEdge = Math.Clamp((first - origin) * width / span, 0, width - 4);
        double rightEdge = Math.Clamp((first + days - origin) * width / span, leftEdge + 4, width);
        var frame = new Border { BorderBrush = accent, BorderThickness = new Thickness(1.5), CornerRadius = new CornerRadius(4),
            Background = highContrast ? null : (Brush)Application.Current.Resources["PreviewTint"],
            Height = 31, Width = rightEdge - leftEdge, IsHitTestVisible = false };
        Put(overview, frame, Gutter + leftEdge, 1);
        ToolTipService.SetToolTip(overview, $"Overview   ·   {Text(all, "earliest")} – {Text(all, "latest")}\nAll matching starts. Click or drag here to jump.");

        int DateAt(double x, bool allDates = false)
        {
            double fraction = Math.Clamp((x - Gutter) / width, 0, 1);
            return allDates
                ? origin + (int)Math.Round(fraction * (span - 1), MidpointRounding.AwayFromZero)
                : first + Math.Min(days - 1, (int)(fraction * days));
        }
        void Restore()
        {
            barsShift.X = axisShift.X = 0;
            Canvas.SetLeft(frame, Gutter + leftEdge);
            cursor.Visibility = Visibility.Collapsed;
            status.Text = initialMessage;
        }
        void Drag(Canvas area, bool navigate)
        {
            uint? held = null;
            double start = 0;
            area.PointerPressed += (_, args) =>
            {
                var pointer = args.GetCurrentPoint(area);
                if (held.HasValue || !Current() || pointer.Position.X < Gutter || OverButton(args.OriginalSource) ||
                    !pointer.Properties.IsLeftButtonPressed || !area.CapturePointer(args.Pointer)) return;
                start = pointer.Position.X;
                held = args.Pointer.PointerId;
                scroll.Focus(FocusState.Pointer);
                args.Handled = true;
            };
            area.PointerMoved += (_, args) =>
            {
                if (!Current()) return;
                double x = args.GetCurrentPoint(area).Position.X;
                if (held != args.Pointer.PointerId)
                {
                    if (held.HasValue) return;
                    cursor.Visibility = ShowIf(!navigate && x >= Gutter && !OverButton(args.OriginalSource));
                    Canvas.SetLeft(cursor, x);
                    status.Text = x < Gutter ? initialMessage : $"{Day(DateAt(x, navigate))}   ·   {(navigate ? "Click or drag to jump" : help)}";
                    return;
                }
                cursor.Visibility = Visibility.Collapsed;
                if (navigate)
                {
                    Canvas.SetLeft(frame, Math.Clamp(x - frame.Width / 2, Gutter, Gutter + width - frame.Width));
                    status.Text = $"Center on {Day(DateAt(x, true))}";
                }
                else
                {
                    double dx = Math.Clamp(x - start, -width, width);
                    double next = Math.Clamp(first - days * dx / width, 1, DateOnly.MaxValue.DayNumber + 2 - days);
                    axisShift.X = barsShift.X = (first - next) * width / days;
                    int day = (int)Math.Round(next, MidpointRounding.AwayFromZero);
                    status.Text = $"{Day(day)} – {Day(day + days - 1)}   ·   Release to pan";
                }
                args.Handled = true;
            };
            area.PointerReleased += async (_, args) =>
            {
                if (held != args.Pointer.PointerId) return;
                held = null;
                double x = args.GetCurrentPoint(area).Position.X;
                area.ReleasePointerCapture(args.Pointer);
                args.Handled = true;
                if (Current() && (navigate || Math.Abs(x - start) >= 4))
                    await GuardAsync(() => navigate ? ShiftView("overview", (x - Gutter) / width) : ShiftView("pan", (start - x) / width));
                Restore();
            };
            area.PointerCanceled += (_, _) => { held = null; Restore(); };
            area.PointerCaptureLost += (_, _) => { if (held.HasValue) { held = null; Restore(); } };
            area.PointerExited += (_, _) => { if (!held.HasValue) Restore(); };
        }
        Drag(overview, true);
        Drag(ruler, false);
        Drag(lanes, false);
        lanes.AddHandler(UIElement.DoubleTappedEvent, new DoubleTappedEventHandler(async (_, args) =>
        {
            if (!Current() || OverButton(args.OriginalSource)) return;
            Point point = args.GetPosition(lanes);
            if (point.X < Gutter || point.X >= Gutter + width) return;
            args.Handled = true;
            int row = (int)(point.Y / RowHeight);
            string? lane = row >= 0 && row < tracks.Length ? Text(tracks[row], "lane") : filters.Lane;
            await GuardAsync(() => EventDialog(date: Day(DateAt(point.X)), lane: lane));
        }), true);
        double wheel = 0, pivot = .5;
        var zoom = Root.DispatcherQueue.CreateTimer();
        zoom.Interval = TimeSpan.FromMilliseconds(55);
        zoom.IsRepeating = false;
        ruler.Unloaded += (_, _) => zoom.Stop();
        ruler.PointerWheelChanged += (_, args) =>
        {
            var point = args.GetCurrentPoint(ruler);
            if (!Current() || point.Position.X < Gutter || point.Properties.IsHorizontalMouseWheel) return;
            args.Handled = true;
            wheel += point.Properties.MouseWheelDelta / 120d;
            pivot = (point.Position.X - Gutter) / width;
            zoom.Stop();
            zoom.Start();
        };
        zoom.Tick += async (_, _) =>
        {
            double factor = Math.Pow(1.35, Math.Clamp(-wheel, -12, 12));
            wheel = 0;
            if (Current()) await GuardAsync(() => ShiftView("zoom", pivot, factor));
        };
        var graph = Stack(ruler, scroll, overview);
        graph.Spacing = 2;
        // The engine has a 280px minimum plotting area. Keep the axis and lanes together below that width.
        FrameworkElement surface = width > 282 ? graph : new ScrollViewer
        {
            Content = graph, HorizontalScrollMode = ScrollMode.Enabled, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
            VerticalScrollMode = ScrollMode.Disabled, VerticalScrollBarVisibility = ScrollBarVisibility.Disabled
        };
        var layout = Stack(surface, status);
        layout.Spacing = 2;
        return layout;
    }
}
