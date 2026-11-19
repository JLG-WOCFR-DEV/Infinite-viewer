//! Native N1 fixture. The runner links the `AppKit` observer from `benches/n1/run.py`.
use anyhow::{Context as _, Result, ensure};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use ui_kit::gpui::{Modifiers, PlatformInput, ScrollDelta, ScrollSource, TouchPhase};
use ui_kit::{
    AppContext as _, Bounds, Focusable as _, KeyDownEvent, Keystroke, ScrollEvent, SharedString, Table,
    TableColumn, TableSource, Window, WindowBounds, WindowOptions, point, px, size,
};

const COLUMNS: usize = 8;
const ROWS: usize = 100_000 / COLUMNS;
struct Thumbnails {
    columns: Vec<TableColumn>,
    last_rendered: Rc<Cell<usize>>,
}

impl TableSource for Thumbnails {
    fn columns(&self) -> &[TableColumn] {
        &self.columns
    }
    fn row_count(&self) -> usize {
        ROWS
    }
    fn cell_text(&self, row: usize, column: usize) -> SharedString {
        self.last_rendered.set(self.last_rendered.get().max(row));
        format!("Tuile {:05}", row * COLUMNS + column).into()
    }
}

// Frame callbacks run before painting. The second callback observes completion of
// the intervening native frame, including submission to the platform renderer.
fn observe_frame(window: &mut Window) -> Rc<Cell<Option<Instant>>> {
    let completed = Rc::new(Cell::new(None));
    let stamp = Rc::clone(&completed);
    window.refresh();
    window.on_next_frame(move |window, _| {
        window.refresh();
        window.on_next_frame(move |_, _| stamp.set(Some(Instant::now())));
    });
    completed
}

fn key(name: &'static str) -> Result<PlatformInput> {
    Ok(PlatformInput::KeyDown(KeyDownEvent {
        keystroke: Keystroke::parse(name).context("invalid benchmark key")?,
        is_held: false,
        prefer_character_input: false,
    }))
}

fn main() {
    let launch = Instant::now();
    ui_kit::application().run(move |cx| {
        if let Err(error) = run(launch, cx) {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
    });
}

fn run(launch: Instant, cx: &mut ui_kit::App) -> Result<()> {
    ui_kit::init(ui_kit::theme::Mode::Light, cx)?;
    let last_rendered = Rc::new(Cell::new(0));
    let source = Thumbnails {
        columns: (0..COLUMNS)
            .map(|i| TableColumn::new(format!("Colonne {i}"), 95.0))
            .collect(),
        last_rendered: Rc::clone(&last_rendered),
    };
    let (handle, grid) = ui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(800.0), px(600.0)),
                cx,
            ))),
            ..WindowOptions::default()
        },
        cx,
        |window, cx| {
            let grid = cx.new(|cx| {
                let grid = Table::new("n1-grid", "Vignettes N1", source, cx);
                if std::env::args().nth(1).as_deref() == Some("variable") {
                    grid.with_benchmark_variable_list()
                } else {
                    grid
                }
            });
            window.focus(&grid.focus_handle(cx), cx);
            grid
        },
    )?;
    cx.activate(true);
    let first = cx.update_window(handle, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(ui_kit::MouseMoveEvent {
                position: point(px(400.0), px(250.0)),
                ..ui_kit::MouseMoveEvent::default()
            }),
            cx,
        );
        observe_frame(window)
    })?;
    cx.spawn(async move |cx| {
        let timer = cx.background_executor().clone();
        // Let AppKit activate AccessKit and expose the initial native tree.
        timer.timer(Duration::from_millis(900)).await;
        let measured: Result<()> = async {
            while first.get().is_none() && launch.elapsed() < Duration::from_secs(10) {
                cx.update_window(handle, |_, window, _| window.refresh())?;
                timer.timer(Duration::from_millis(16)).await;
            }
            let first = first.get().context("first native frame missing")?;
            println!("first_us {}", first.duration_since(launch).as_micros());
            for (phase, count) in [("wheel", 32), ("keyboard", 32), ("end", 1)] {
                for sample in 0..count {
                    let previous = last_rendered.replace(0);
                    let input = match phase {
                        "wheel" => PlatformInput::Scroll(ScrollEvent {
                            position: point(px(400.0), px(250.0)),
                            delta: ScrollDelta::Lines(point(0.0, -4.0)),
                            modifiers: Modifiers::default(),
                            touch_phase: TouchPhase::Moved,
                            source: ScrollSource::Pointer,
                        }),
                        "keyboard" => key("pagedown")?,
                        _ => key("end")?,
                    };
                    let start = Instant::now();
                    cx.update_window(handle, |_, window, cx| window.dispatch_event(input, cx))?;
                    // Drain entity notifications before drawing the updated scene. Time through
                    // native-window scene construction, independently of display-link cadence.
                    cx.update_window(handle, |_, window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                    })?;
                    let elapsed = start.elapsed().as_micros();
                    let last = last_rendered.get();
                    if phase == "wheel" {
                        ensure!(last > previous, "wheel did not move: {previous} -> {last}");
                    } else {
                        let expected = if phase == "end" { ROWS - 1 } else { sample * 20 };
                        let selected = grid.read_with(cx, |table, _| table.selected());
                        ensure!(
                            selected == Some(expected) && last >= expected,
                            "key failed at {expected}"
                        );
                    }
                    println!("{phase}_us {elapsed}");
                    timer.timer(Duration::from_millis(20)).await;
                }
            }
            // Let deferred scroll-to-item and the native accessibility adapter settle at End.
            for _ in 0..8 {
                timer.timer(Duration::from_millis(100)).await;
                cx.update_window(handle, |_, window, _| window.refresh())?;
            }
            Ok(())
        }
        .await;
        if let Err(error) = measured {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
    Ok(())
}
