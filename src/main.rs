use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    io::{self, Stdout},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, anyhow};
use clap::Parser;
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
        MouseButton, MouseEventKind,
    },
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

#[derive(Parser, Debug)]
#[command(name = "hardmv")]
#[command(about = "Move files by pushing them into directory boxes.")]
struct Args {
    /// Directory whose files should be shown
    #[arg(default_value = ".")]
    path: PathBuf,

    /// Actually move files; without this flag hardmv is a safe simulation
    #[arg(long)]
    apply: bool,
}

#[derive(Clone, Debug)]
struct FileObject {
    path: PathBuf,
    name: String,
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    mass: f64,
    modified: SystemTime,
}

impl FileObject {
    fn from_entry(path: PathBuf, x: f64, y: f64, now: SystemTime) -> Result<Self> {
        let metadata = fs::symlink_metadata(&path)?;
        let size = metadata.len() as f64;
        Ok(Self {
            name: path
                .file_name()
                .ok_or_else(|| anyhow!("entry has no file name"))?
                .to_string_lossy()
                .into_owned(),
            path,
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            mass: 1.0 + (size + 1.0).ln() / 4.0,
            modified: metadata.modified().unwrap_or(now),
        })
    }
}

#[derive(Clone, Debug)]
struct DirectoryBox {
    path: PathBuf,
    name: String,
    rect: Rect,
    home_rect: Rect,
}

struct App {
    root: PathBuf,
    objects: Vec<FileObject>,
    boxes: Vec<DirectoryBox>,
    selected: usize,
    gravity: bool,
    box_motion: bool,
    box_motion_elapsed: f64,
    apply: bool,
    status: String,
    notice: Option<(String, Instant)>,
    highlighted_box: Option<PathBuf>,
    width: u16,
    height: u16,
}

impl App {
    fn new(root: PathBuf, apply: bool) -> Result<Self> {
        let root = root
            .canonicalize()
            .with_context(|| format!("cannot open {}", root.display()))?;
        let (mut files, mut directories) = read_directory(&root)?;
        if files.is_empty() {
            files.push(FileObject {
                path: PathBuf::new(),
                name: "Directory is empty".into(),
                x: 3.0,
                y: 3.0,
                vx: 0.0,
                vy: 0.0,
                mass: 1.0,
                modified: SystemTime::now(),
            });
        }
        let width = 80;
        let height = 24;
        layout_entries(&mut files, &mut directories, width, height);
        Ok(Self {
            root,
            objects: files,
            boxes: directories,
            selected: 0,
            gravity: true,
            box_motion: true,
            box_motion_elapsed: 0.0,
            apply,
            status: if apply {
                "APPLY MODE: dropping into a box moves the real file".into()
            } else {
                "DRY RUN: files will not be changed (use --apply to move)".into()
            },
            notice: None,
            highlighted_box: None,
            width,
            height,
        })
    }

    fn selected_mut(&mut self) -> Option<&mut FileObject> {
        self.objects.get_mut(self.selected)
    }

    fn select_next(&mut self) {
        if !self.objects.is_empty() {
            self.selected = (self.selected + 1) % self.objects.len();
        }
    }

    fn push(&mut self, dx: f64, dy: f64, strength: f64) {
        if let Some(object) = self.selected_mut() {
            object.vx += dx * strength / object.mass;
            object.vy += dy * strength / object.mass;
            self.status = format!("Pushed {} (mass {:.1}×)", object.name, object.mass);
        }
    }

    fn resize(&mut self, width: u16, height: u16) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        layout_boxes(&mut self.boxes, width, height);
        let play_width = width.saturating_sub(2) as f64;
        for object in &mut self.objects {
            object.x = object.x.clamp(1.0, play_width);
            object.y = object.y.clamp(1.0, height.saturating_sub(6) as f64);
        }
    }

    fn reset(&mut self) -> Result<()> {
        let (mut files, mut directories) = read_directory(&self.root)?;
        if files.is_empty() {
            self.objects.clear();
            self.selected = 0;
            self.status = "Directory is now empty".into();
        } else {
            layout_entries(&mut files, &mut directories, self.width, self.height);
            self.objects = files;
            self.selected = 0;
            self.boxes = directories;
            self.status = "Positions reset from disk".into();
        }
        Ok(())
    }

    fn update(&mut self, dt: f64) -> Result<()> {
        let width = self.width.max(2) as f64;
        let floor = self.floor_y() as f64;
        for object in &mut self.objects {
            if self.gravity {
                object.vy += 18.0 * dt;
            }
            let damping = (-2.2 * dt).exp();
            object.vx *= damping;
            object.vy *= damping;
            object.x += object.vx * dt;
            object.y += object.vy * dt;

            if object.x < 1.0 {
                object.x = 1.0;
                object.vx = object.vx.abs() * 0.55;
            }
            if object.x > width - 2.0 {
                object.x = width - 2.0;
                object.vx = -object.vx.abs() * 0.55;
            }
            if object.y < 1.0 {
                object.y = 1.0;
                object.vy = object.vy.abs() * 0.55;
            }
            if object.y > floor {
                object.y = floor;
                object.vy = -object.vy.abs() * 0.35;
            }
        }

        let floor_y = self.floor_y();
        if self.box_motion && !self.boxes.is_empty() {
            self.box_motion_elapsed += dt;
            let cycle = 6.0;
            let total_cycles = (self.box_motion_elapsed / cycle).floor() as usize;
            let progress = (self.box_motion_elapsed / cycle).fract();
            let eased = progress * progress * (3.0 - 2.0 * progress);
            let slots = self
                .boxes
                .iter()
                .map(|box_| box_.home_rect)
                .collect::<Vec<_>>();
            for (index, box_) in self.boxes.iter_mut().enumerate() {
                let from = slots[(index + total_cycles) % slots.len()];
                let to = slots[(index + total_cycles + 1) % slots.len()];
                box_.rect = Rect {
                    x: interpolate(from.x, to.x, eased),
                    y: interpolate(from.y, to.y, eased),
                    width: from.width,
                    height: from.height,
                };
                debug_assert!(
                    box_.rect.bottom() <= floor_y,
                    "box {index} moved below the floor"
                );
            }
        } else {
            for box_ in &mut self.boxes {
                box_.rect = box_.home_rect;
            }
        }

        Ok(())
    }

    fn floor_y(&self) -> u16 {
        self.height.saturating_sub(5).saturating_mul(3) / 4
    }

    fn is_grounded(&self, object: &FileObject) -> bool {
        self.gravity && object.y >= self.floor_y() as f64 - 0.5
    }

    fn display_position(&self, index: usize) -> (u16, u16) {
        let floor = self.floor_y();
        let object = &self.objects[index];
        if !self.is_grounded(object) {
            return (
                object.x.round().max(0.0) as u16,
                object.y.round().max(0.0) as u16,
            );
        }

        let grounded_index = self
            .objects
            .iter()
            .take(index)
            .filter(|candidate| self.is_grounded(candidate))
            .count();
        let left_width = if self.boxes.is_empty() {
            self.width.saturating_sub(2)
        } else {
            self.width.saturating_mul(2) / 3
        };
        let slot_width = 18u16;
        let columns = (left_width / slot_width).max(1) as usize;
        let row_capacity = self.height.saturating_sub(4).saturating_sub(floor).max(1);
        let row = grounded_index / columns;
        let column = grounded_index % columns;
        let visible_row = (row as u16).min(row_capacity - 1);
        (
            1 + column as u16 * slot_width,
            floor.saturating_add(1 + visible_row),
        )
    }

    fn box_at_selected(&self) -> Option<&DirectoryBox> {
        let object = self.objects.get(self.selected)?;
        let point = (object.x.round() as u16, object.y.round() as u16);
        self.boxes.iter().find(|box_| inside(point, box_.rect))
    }

    fn show_hovered_box(&mut self) {
        if self.notice.is_some() {
            return;
        }
        let target_name = self.box_at_selected().map(|box_| box_.name.clone());
        if let Some(name) = target_name {
            self.status = format!("Inside {name}/ — press Space or release mouse to move");
        }
    }

    fn check_drops(&mut self) -> Result<()> {
        let Some(target) = self.box_at_selected().cloned() else {
            self.status = "Move the selected file into a folder box".into();
            return Ok(());
        };
        let object = self
            .objects
            .get(self.selected)
            .expect("selected object exists");
        let source = object.path.clone();
        if source.as_os_str().is_empty() {
            return Ok(());
        }
        let name = object.name.clone();
        let destination = target.path.join(&name);
        if destination.exists() {
            self.status = format!("Blocked: {} already exists in {}", name, target.name);
            return Ok(());
        }

        if self.apply {
            fs::rename(&source, &destination).with_context(|| {
                format!(
                    "failed to move {} into {}",
                    source.display(),
                    target.path.display()
                )
            })?;
            self.status = format!("✓ MOVED {name} → {}/", target.name);
            self.notice = Some((
                format!("MOVED\n{name}\n→ {}/", target.name),
                Instant::now() + Duration::from_secs(3),
            ));
        } else {
            self.status = format!("✓ DRY RUN: {name} → {}/", target.name);
            self.notice = Some((
                format!("DRY RUN\n{name}\n→ {}/", target.name),
                Instant::now() + Duration::from_secs(3),
            ));
        }
        self.highlighted_box = Some(target.path.clone());
        self.objects.remove(self.selected);
        if self.objects.is_empty() {
            self.selected = 0;
        } else {
            self.selected %= self.objects.len();
        }
        Ok(())
    }

    fn expire_notice(&mut self) {
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.notice = None;
            self.highlighted_box = None;
        }
    }

    fn move_with_mouse(&mut self, column: u16, row: u16) {
        if let Some(object) = self.selected_mut() {
            let old_x = object.x;
            let old_y = object.y;
            object.x = column as f64;
            object.y = row as f64;
            object.vx = (object.x - old_x) * 8.0;
            object.vy = (object.y - old_y) * 8.0;
        }
    }

    fn select_at(&mut self, column: u16, row: u16) -> bool {
        let x = column.saturating_sub(1) as f64;
        let y = row.saturating_sub(1) as f64;
        let nearest = self
            .objects
            .iter()
            .enumerate()
            .min_by_key(|(index, _)| {
                let (display_x, display_y) = self.display_position(*index);
                let dx = display_x as f64 - x;
                let dy = display_y as f64 - y;
                (dx * dx + dy * dy * 12.0) as i64
            })
            .map(|(index, _)| {
                let (display_x, display_y) = self.display_position(index);
                (
                    index,
                    (display_x as f64 - x).hypot((display_y as f64 - y) * 3.0),
                )
            });
        if let Some((index, distance)) = nearest
            && distance < 5.0
        {
            self.selected = index;
            return true;
        }
        false
    }
}

fn read_directory(root: &Path) -> Result<(Vec<FileObject>, Vec<DirectoryBox>)> {
    let now = SystemTime::now();
    let mut files = Vec::new();
    let mut directories = Vec::new();
    for entry in fs::read_dir(root).with_context(|| format!("failed to read {}", root.display()))? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_file() || file_type.is_symlink() {
            let mut hasher = DefaultHasher::new();
            entry.file_name().hash(&mut hasher);
            let hash = hasher.finish();
            files.push(FileObject::from_entry(
                entry.path(),
                2.0 + (hash % 20) as f64,
                1.0 + ((hash >> 8) % 10) as f64,
                now,
            )?);
        } else if file_type.is_dir() {
            directories.push(DirectoryBox {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: entry.path(),
                rect: Rect::default(),
                home_rect: Rect::default(),
            });
        }
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    directories.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((files, directories))
}

fn layout_entries(files: &mut [FileObject], boxes: &mut [DirectoryBox], width: u16, height: u16) {
    let play_width = if boxes.is_empty() {
        width
    } else {
        width.saturating_mul(2) / 3
    };
    let columns = ((play_width.saturating_sub(4)) / 13).max(1) as usize;
    for (index, object) in files.iter_mut().enumerate() {
        object.x = 2.0 + (index % columns * 12) as f64;
        object.y = 1.0 + (index / columns * 2) as f64;
        object.x = object.x.min(play_width.saturating_sub(2).max(1) as f64);
        object.y = object.y.min(height.saturating_sub(7).max(1) as f64);
        object.vx = 0.0;
        object.vy = 0.0;
    }
    layout_boxes(boxes, width, height);
}

fn layout_boxes(boxes: &mut [DirectoryBox], width: u16, height: u16) {
    if boxes.is_empty() {
        return;
    }
    let x = width.saturating_mul(2) / 3;
    let available_width = width.saturating_sub(x).max(1);
    let floor = height.saturating_sub(5).saturating_mul(3) / 4;
    let available_height = floor.saturating_sub(1).max(1);
    let max_rows = (available_height / 3).max(1);
    let columns = (boxes.len().div_ceil(max_rows as usize)).max(1) as u16;
    let rows = boxes.len().div_ceil(columns as usize).max(1) as u16;
    let box_width = available_width / columns.max(1);
    let box_height = available_height / rows.max(1);
    for (index, box_) in boxes.iter_mut().enumerate() {
        let column = index as u16 / rows;
        let row = index as u16 % rows;
        let box_x = x.saturating_add(column.saturating_mul(box_width));
        let box_y = 1u16.saturating_add(row.saturating_mul(box_height));
        let remaining_width = width.saturating_sub(box_x);
        let home_rect = Rect {
            x: box_x,
            y: box_y,
            width: if column + 1 == columns {
                remaining_width
            } else {
                box_width
            },
            height: box_height.min(floor.saturating_sub(box_y)),
        };
        box_.home_rect = home_rect;
        box_.rect = home_rect;
    }
}

fn interpolate(from: u16, to: u16, progress: f64) -> u16 {
    ((1.0 - progress) * from as f64 + progress * to as f64).round() as u16
}

fn inside((x, y): (u16, u16), rect: Rect) -> bool {
    rect.width > 0
        && rect.height > 0
        && x >= rect.x
        && x < rect.x + rect.width
        && y >= rect.y
        && y < rect.y + rect.height
}

fn age_hours(time: SystemTime) -> f64 {
    SystemTime::now()
        .duration_since(time)
        .unwrap_or_default()
        .as_secs_f64()
        / 3600.0
}

fn file_style(object: &FileObject, selected: bool) -> Style {
    let hours = age_hours(object.modified);
    let base = if hours < 1.0 {
        Color::Red
    } else if hours < 24.0 {
        Color::Yellow
    } else if hours > 24.0 * 30.0 {
        Color::Gray
    } else {
        Color::Cyan
    };
    let mut style = Style::default().fg(base);
    if selected {
        style = style.add_modifier(Modifier::BOLD | Modifier::REVERSED);
    }
    style
}

fn render(app: &App, frame: &mut ratatui::Frame) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(1),
            Constraint::Length(2),
            Constraint::Length(1),
        ])
        .split(frame.area());
    let world = rows[0];
    let border = Block::default()
        .borders(Borders::ALL)
        .title(" hardmv — physical file space ")
        .border_style(Color::DarkGray);
    frame.render_widget(border, world);
    let floor_y = world.y + app.floor_y().min(world.height.saturating_sub(2));
    let floor_line = "─".repeat(world.width.saturating_sub(2) as usize);
    frame.render_widget(
        Paragraph::new(floor_line).style(Style::default().fg(Color::DarkGray)),
        Rect {
            x: world.x + 1,
            y: floor_y,
            width: world.width.saturating_sub(2),
            height: 1,
        },
    );

    for box_ in &app.boxes {
        let highlighted = app.highlighted_box.as_deref() == Some(box_.path.as_path());
        let block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" {} / ", box_.name))
            .style(if highlighted {
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Blue)
            });
        frame.render_widget(
            block,
            Rect {
                x: box_.rect.x.saturating_add(world.x),
                y: box_.rect.y.saturating_add(world.y),
                width: box_
                    .rect
                    .width
                    .min(world.width.saturating_sub(box_.rect.x + world.x)),
                height: box_
                    .rect
                    .height
                    .min(world.height.saturating_sub(box_.rect.y + world.y)),
            },
        );
    }

    for (index, object) in app.objects.iter().enumerate() {
        let (display_x, display_y) = app.display_position(index);
        let x = world.x + display_x;
        let y = world.y + display_y;
        if x >= world.x + world.width || y >= world.y + world.height {
            continue;
        }
        let dust = if age_hours(object.modified) > 24.0 * 30.0 {
            "░ "
        } else {
            ""
        };
        let on_floor = app.is_grounded(object);
        let symbol = if index == app.selected {
            "◆"
        } else if on_floor {
            "▴"
        } else {
            "●"
        };
        let max_width = (world.x + world.width).saturating_sub(x).min(18);
        if max_width == 0 {
            continue;
        }
        let label = truncate(&object.name, max_width as usize);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(format!("{dust}{symbol} ")),
                Span::raw(label),
            ]))
            .style(file_style(object, index == app.selected)),
            Rect {
                x,
                y,
                width: max_width,
                height: 1,
            },
        );
    }

    let mode = if app.apply { "APPLY" } else { "DRY RUN" };
    let gravity = if app.gravity { "ON" } else { "OFF" };
    let box_motion = if app.box_motion { "ON" } else { "OFF" };
    let selected = app
        .objects
        .get(app.selected)
        .map(|object| object.name.as_str())
        .unwrap_or("none");
    frame.render_widget(
        Paragraph::new(format!(
            " {}  |  Files: {}  |  Selected: {selected}  |  Gravity: {gravity}  |  Boxes: {box_motion}",
            app.status,
            app.objects.len()
        ))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" {mode} ")),
        ),
        rows[1],
    );
    frame.render_widget(
        Paragraph::new(
            "←↓↑→/HJKL push  Shift=throw  Space drop  Tab select  G gravity  M boxes  R reset  Q quit",
        )
        .style(Style::default().fg(Color::DarkGray)),
        rows[2],
    );

    if let Some((message, _)) = &app.notice {
        let width = 36u16.min(frame.area().width.saturating_sub(4)).max(10);
        let height = 5u16.min(frame.area().height.saturating_sub(4)).max(3);
        let x = frame.area().x + frame.area().width.saturating_sub(width) / 2;
        let y = frame.area().y + frame.area().height.saturating_sub(height) / 2;
        frame.render_widget(
            Paragraph::new(message.clone())
                .alignment(ratatui::layout::Alignment::Center)
                .style(
                    Style::default()
                        .fg(Color::Black)
                        .bg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                )
                .block(Block::default().borders(Borders::ALL)),
            Rect {
                x,
                y,
                width,
                height,
            },
        );
    }
}

fn truncate(text: &str, width: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= width {
        text.to_owned()
    } else if width > 1 {
        format!("{}…", chars[..width - 1].iter().collect::<String>())
    } else {
        chars.first().copied().unwrap_or(' ').to_string()
    }
}

fn run_app(terminal: &mut Terminal<CrosstermBackend<Stdout>>, app: &mut App) -> Result<()> {
    let mut previous = Instant::now();
    loop {
        terminal.draw(|frame| {
            let area = frame.area();
            app.resize(area.width, area.height);
            render(app, frame);
        })?;

        let timeout = Duration::from_millis(33);
        if event::poll(timeout)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    let strength = if key.modifiers.contains(KeyModifiers::SHIFT) {
                        24.0
                    } else {
                        10.0
                    };
                    match key.code {
                        KeyCode::Char('q') | KeyCode::Esc => break,
                        KeyCode::Tab => app.select_next(),
                        KeyCode::Char('g') => app.gravity = !app.gravity,
                        KeyCode::Char('m') => {
                            app.box_motion = !app.box_motion;
                            if !app.box_motion {
                                app.box_motion_elapsed = 0.0;
                            }
                        }
                        KeyCode::Char('r') => app.reset()?,
                        KeyCode::Char(' ') => app.check_drops()?,
                        KeyCode::Left | KeyCode::Char('h') => app.push(-1.0, 0.0, strength),
                        KeyCode::Right | KeyCode::Char('l') => app.push(1.0, 0.0, strength),
                        KeyCode::Up | KeyCode::Char('k') => app.push(0.0, -1.0, strength),
                        KeyCode::Down | KeyCode::Char('j') => app.push(0.0, 1.0, strength),
                        _ => {}
                    }
                }
                Event::Mouse(mouse) => match mouse.kind {
                    MouseEventKind::Down(MouseButton::Left) => {
                        app.select_at(mouse.column, mouse.row);
                    }
                    MouseEventKind::Drag(MouseButton::Left) => {
                        app.move_with_mouse(
                            mouse.column.saturating_sub(2),
                            mouse.row.saturating_sub(2),
                        );
                    }
                    MouseEventKind::Up(MouseButton::Left) => app.check_drops()?,
                    _ => {}
                },
                Event::Resize(width, height) => app.resize(width, height),
                _ => {}
            }
        }

        let now = Instant::now();
        let dt = now.duration_since(previous).as_secs_f64().min(0.05);
        previous = now;
        app.update(dt)?;
        app.show_hovered_box();
        app.expire_notice();
    }
    Ok(())
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    Terminal::new(CrosstermBackend::new(stdout)).map_err(Into::into)
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> Result<()> {
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    Ok(())
}

fn main() -> Result<()> {
    let args = Args::parse();
    let mut app = App::new(args.path, args.apply)?;
    let mut terminal = setup_terminal()?;
    let run_result = run_app(&mut terminal, &mut app);
    let restore_result = restore_terminal(&mut terminal);
    run_result?;
    restore_result
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::UNIX_EPOCH;

    #[test]
    fn truncates_long_names() {
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("abc", 4), "abc");
    }

    #[test]
    fn point_collision_uses_half_open_rectangle() {
        let rect = Rect::new(4, 5, 3, 2);
        assert!(inside((4, 5), rect));
        assert!(inside((6, 6), rect));
        assert!(!inside((7, 6), rect));
    }

    #[test]
    fn directory_boxes_stay_above_the_floor() {
        let mut boxes = (0..14)
            .map(|index| DirectoryBox {
                path: PathBuf::from(format!("dir-{index}")),
                name: format!("dir-{index}"),
                rect: Rect::default(),
                home_rect: Rect::default(),
            })
            .collect::<Vec<_>>();
        layout_boxes(&mut boxes, 80, 24);

        let floor = 14;
        assert!(
            boxes
                .iter()
                .all(|box_| box_.rect.y + box_.rect.height <= floor)
        );
        assert!(
            boxes
                .iter()
                .all(|box_| box_.rect.width > 0 && box_.rect.height > 0)
        );
    }

    #[test]
    fn grounded_files_get_distinct_display_slots() {
        let now = SystemTime::now();
        let objects = (0..9)
            .map(|index| FileObject {
                path: PathBuf::from(format!("file-{index}")),
                name: format!("file-{index}"),
                x: 10.0,
                y: 14.0,
                vx: 0.0,
                vy: 0.0,
                mass: 1.0,
                modified: now,
            })
            .collect();
        let app = App {
            root: PathBuf::new(),
            objects,
            boxes: Vec::new(),
            selected: 0,
            gravity: true,
            box_motion: true,
            box_motion_elapsed: 0.0,
            apply: false,
            status: String::new(),
            notice: None,
            highlighted_box: None,
            width: 80,
            height: 24,
        };
        let positions = (0..app.objects.len())
            .map(|index| app.display_position(index))
            .collect::<std::collections::HashSet<_>>();

        assert_eq!(positions.len(), app.objects.len());
    }

    #[test]
    fn moving_directory_boxes_stay_in_their_layout_slots() {
        let mut boxes = (0..14)
            .enumerate()
            .map(|(index, _)| DirectoryBox {
                path: PathBuf::from(format!("dir-{index}")),
                name: format!("dir-{index}"),
                rect: Rect::default(),
                home_rect: Rect::default(),
            })
            .collect::<Vec<_>>();
        layout_boxes(&mut boxes, 80, 24);

        let mut app = App {
            root: PathBuf::new(),
            objects: Vec::new(),
            boxes,
            selected: 0,
            gravity: true,
            box_motion: true,
            box_motion_elapsed: 0.0,
            apply: false,
            status: String::new(),
            notice: None,
            highlighted_box: None,
            width: 80,
            height: 24,
        };

        for _ in 0..120 {
            app.update(1.0 / 30.0).unwrap();
        }
        assert!(
            app.boxes
                .iter()
                .all(|box_| box_.rect.bottom() <= app.floor_y())
        );
    }

    #[test]
    fn apply_mode_controls_real_moves() -> Result<()> {
        let unique = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root =
            std::env::temp_dir().join(format!("hardmv-test-{}-{unique}", std::process::id()));
        fs::create_dir_all(root.join("archive"))?;
        fs::write(root.join("note.txt"), "test")?;

        let mut app = App::new(root.clone(), false)?;
        place_selected_in_first_box(&mut app);
        app.check_drops()?;
        assert!(root.join("note.txt").exists());
        assert!(!root.join("archive/note.txt").exists());

        app.apply = true;
        app.reset()?;
        place_selected_in_first_box(&mut app);
        app.check_drops()?;
        assert!(!root.join("note.txt").exists());
        assert!(root.join("archive/note.txt").exists());

        fs::remove_dir_all(root)?;
        Ok(())
    }

    fn place_selected_in_first_box(app: &mut App) {
        let rect = app.boxes[0].rect;
        let object = app.selected_mut().unwrap();
        object.x = rect.x as f64 + 1.0;
        object.y = rect.y as f64 + 1.0;
    }
}
