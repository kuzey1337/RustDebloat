use crate::common::*;
use crate::engine::{OpState, Previous};
use crate::frame::Frame;
use crate::journal::Record;
use crate::prefs::{Prefs, RestoreMode};
use crate::programs::Program;
use crate::render::{Painter, write_png};
use crate::scan::ScanResult;
use crate::selftest::Report;
use crate::ui::*;
use crate::{lang, theme};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Imaging::IWICBitmap;

pub const WIDTH: f32 = 1240.0;
pub const HEIGHT: f32 = 780.0;

pub struct Stage {
    pub a: Ui,
    pub rx: Receiver<Message>,
    pub image: IWICBitmap,
    pub width: f32,
    pub height: f32,
    pub folder: PathBuf,
}

impl Stage {
    pub fn new(folder: &Path) -> Stage {
        let (tx, rx) = channel();
        let mut c = Painter::new().unwrap();
        let image = c.to_image(WIDTH as u32, HEIGHT as u32).unwrap();
        let a = Ui::new(Frame::new(c), Messenger { tx, wake: Arc::new(|| {}) }, Prefs::default());
        Stage { a, rx, image, width: WIDTH, height: HEIGHT, folder: folder.into() }
    }
    pub fn size(&mut self, width: f32, height: f32, scale: f32) {
        self.a.frame.c.scale = scale;
        self.image = self.a.frame.c.to_image((width * scale) as u32, (height * scale) as u32).unwrap();
        (self.width, self.height) = (width, height);
        self.draw();
    }
    pub fn wait_for(&mut self, most: Duration, accept: impl Fn(&Ui) -> bool) {
        let last = Instant::now() + most;
        while !accept(&self.a) && Instant::now() < last {
            if let Ok(h) = self.rx.recv_timeout(Duration::from_millis(20)) {
                self.a.handle_message(h);
            }
        }
    }

    pub fn draw(&mut self) {
        while self.a.step(0.05) {}
        assert!(self.a.draw(self.width, self.height), "could not draw");
    }
    pub fn shoot(&mut self, name: &str) {
        self.draw();
        write_png(&self.image, &self.folder.join(format!("{name}.png"))).unwrap();
    }

    pub fn go(&mut self, id: &str) {
        let category = self.a.categories.iter().any(|k| k.id == id);
        let homes = self.a.last.as_ref().map(|s| s.catalog.categories.clone()).unwrap_or_default();
        self.a.open(homes.iter().find(|c| c.id == id).map_or(id, |c| c.page.as_str()));
        if category {
            self.a.perform(Action::Filter(0));
            let b = self.section(id);
            self.a.perform(b);
        }
        self.a.mouse(None);
        self.draw();
    }

    pub fn click(&mut self, e: Action) -> bool {
        self.draw();
        let Some(k) = self.a.frame.regions.iter().rev().find(|b| b.e == e).map(|b| b.k) else { return false };
        let (x, y) = (k.x + k.w * 0.4, k.y + k.h * 0.5);
        self.a.mouse(Some((x, y)));
        self.draw();
        if self.a.frame.locate(x, y).map(|b| b.e) != Some(e) {
            return false;
        }
        self.a.press(x, y);
        self.a.release(x, y);
        self.draw();
        true
    }

    pub fn row(&mut self, name: &str) -> Option<Spot> {
        let y = self.a.visible.iter().copied().find(|y| self.a.item(*y).is_some_and(|k| k.name == name))?;
        self.a.set_focus(Action::Card(y));
        self.a.frame.focus_visible = false;
        Some(y)
    }
    pub fn tick(&mut self, name: &str) -> bool {
        self.row(name).is_some_and(|y| self.click(Action::SelectCard(y)))
    }
    pub fn press_keys(&mut self, l: &[u32]) {
        for t in l {
            self.a.key_down(*t, false, false);
            self.draw();
        }
    }
    pub fn section(&self, id: &str) -> Action {
        Action::Card(Spot::Section(self.a.sections.iter().position(|b| b.id == id).unwrap()))
    }
    pub fn page_no(&self, id: &str) -> usize {
        self.a.pages.iter().position(|s| s.id == id).unwrap()
    }
    pub fn rows(&self) -> Vec<Spot> {
        self.a.visible.iter().copied().filter(|y| !matches!(y, Spot::Section(_))).collect()
    }
}

fn columns_fit(r: &mut Report, s: &mut Stage, name: &str) {
    let columns = s.a.columns;
    for c in columns.iter().filter(|c| !c.texts().is_empty()) {
        let width = crate::screens::column_width(&mut s.a.frame, *c);
        let mut texts = c.texts();
        if *c == Column::Status {
            texts.extend(s.rows().iter().map(|y| s.a.item(*y).unwrap().status().0));
        }
        let cut: Vec<&str> = texts.into_iter().filter(|m| s.a.frame.c.width(m, c.style()) > width).collect();
        r.check(cut.is_empty(), format!("{name} {c:?}: nothing is cut off {cut:?}"));
    }
}

fn choices_fit(r: &mut Report, s: &mut Stage, name: &str) {
    if !s.a.in_choices() {
        return;
    }
    s.draw();
    let place = |s: &Stage, e: Action| s.a.frame.regions.iter().find(|b| b.e == e).map(|b| b.k);
    let mut cut = vec![];
    for (i, m) in crate::choices::MODES.iter().map(|m| lang::translate(m.1)).enumerate() {
        let part = place(s, Action::Mode(i)).map_or(0.0, |k| k.w);
        if s.a.frame.c.width(m, crate::frame::HALF) + 6.0 > part {
            cut.push(m.into());
        }
    }
    for i in 0..s.a.sections.len() {
        let Some(row) = place(s, Action::Card(Spot::Section(i))) else { continue };
        let b = &s.a.sections[i];
        let (id, desc, l) = (b.name.clone(), b.desc.clone(), b.l.clone());
        let Some(first) = place(s, Action::Choose(l[0])) else { continue };
        for i in l {
            let m = s.a.items[i].option.clone();
            if s.a.frame.c.width(&m, crate::frame::HALF) + 8.0 > first.w {
                cut.push(m);
            }
        }
        let room = first.x - row.x - 40.0;
        if s.a.frame.c.width(&id, crate::frame::NAME) > room {
            cut.push(id);
        }
        if s.a.frame.c.wrapped_height(&desc, crate::screens::MEDIUM, room) + 22.0 > row.h {
            cut.push(desc);
        }
    }
    r.check(cut.is_empty(), format!("{name} NVIDIA: nothing is cut off {cut:?}"));
}

fn startup_page(r: &mut Report, s: &mut Stage) {
    s.a.perform(Action::Unselect);
    for u in s.a.items.iter_mut().filter_map(|k| k.startup.as_mut()) {
        u.cost = None;
    }
    s.go("startup");
    columns_fit(r, s, "en");
    let Some(y) = s.rows().into_iter().find(|y| s.a.item(*y).unwrap().selectable) else {
        return r.write("  no startup program, skipped");
    };
    s.a.set_focus(Action::Card(y));
    r.check(s.click(Action::Card(y)) && s.a.item(y).unwrap().status().0 == "Will be turned off", "it can be selected");
    s.shoot("5-startup-selected");
    let info =
        |s: &Stage| s.a.details.info.iter().find(|b| b.0 == "Startup impact").map(|b| b.1.clone()).unwrap_or_default();
    r.check(info(s).starts_with("Unknown"), format!("without data the impact is unknown: {}", info(s)));
    let costs = [(1400, 12 << 20), (400, 100 << 10), (20, 9000)];
    for (n, k) in s.a.items.iter_mut().filter(|k| k.kind == "startup").enumerate() {
        let (cpu_ms, disk) = costs[n % 3];
        k.startup.as_mut().unwrap().cost = (n < 7).then_some(crate::impact::Cost { cpu_ms, disk });
    }
    s.a.last.as_mut().unwrap().impact_time = "2026-12-30".into();
    s.a.perform(Action::Unselect);
    let n = s.a.columns.iter().position(|c| *c == Column::Impact).unwrap() + 1;
    r.check(s.click(Action::Column(n)), "the impact column sorts");
    let order: Vec<&str> = s.rows().iter().map(|y| s.a.item(*y).unwrap().impact().0).collect();
    let rank = |m: &&str| ["High", "Medium", "Low", "Unknown"].iter().position(|x| x == m);
    r.check(order.is_sorted_by_key(rank), format!("highest impact first: {order:?}"));
    s.shoot("5-startup-impact");
    r.check(info(s).starts_with("High, 1.4 s"), format!("the panel gives the numbers: {}", info(s)));
}

fn cleanup_page(r: &mut Report, s: &mut Stage) {
    s.a.perform(Action::Unselect);
    s.go("cleanup");
    let groups: Vec<(usize, &'static str, usize)> =
        s.a.sections.iter().enumerate().map(|(i, b)| (i, b.bucket.unwrap().id, b.l.len())).collect();
    r.write(format!("  cleanup groups {groups:?}"));
    let Some(&(g, id, n)) = groups.iter().filter(|x| x.1 != "downloads").max_by_key(|x| x.2) else {
        return r.write("  nothing to clean, skipped");
    };
    let (card, rect) = (Action::Card(Spot::Section(g)), Action::SelectSection(Spot::Section(g)));
    let first = s.rows().len();
    r.check(
        s.click(card) && s.rows().len() == first + n && s.a.selected_count() == 0,
        format!("opening {id} shows its {n} items without selecting them"),
    );
    s.shoot("5-cleanup-open");
    r.check(
        s.click(rect) && s.a.items.iter().filter(|k| k.bucket == id).all(|k| k.selected) && s.a.selected_count() == 1,
        "the group checkbox selects all and counts as one change",
    );
    let y = Spot::Original(s.a.sections[g].l[0]);
    s.a.set_focus(Action::Card(y));
    r.check(
        s.click(Action::Card(y))
            && !s.a.item(y).unwrap().selected
            && s.a.items.iter().filter(|k| k.bucket == id && k.selected).count() == n - 1,
        "one of them is removed with a click",
    );
    s.shoot("5-cleanup-partial");
    r.check(
        s.click(rect) && s.a.items.iter().filter(|k| k.bucket == id).all(|k| k.selected),
        "the checkbox completes a partial selection",
    );
    r.check(s.click(rect) && s.a.selected_count() == 0, "pressing again clears them all");
    s.click(card);
    if let Some(&(g, _, n)) = groups.iter().find(|x| x.1 == "downloads") {
        let card = Action::Card(Spot::Section(g));
        s.a.set_focus(card);
        s.click(card);
        r.check(
            !s.a.frame.regions.iter().any(|b| b.e == Action::SelectSection(Spot::Section(g))),
            "downloads have no select-all checkbox",
        );
        s.press_keys(&[32]);
        s.a.perform(Action::Batch);
        let selected = s.a.items.iter().filter(|k| k.selected).map(|k| k.bucket).collect::<Vec<_>>();
        r.check(
            !selected.iter().any(|o| matches!(*o, "downloads" | "trash" | "components" | "shader")),
            "Select leftovers skips personal files and the bin",
        );
        s.a.perform(Action::Unselect);
        if !s.a.is_open.contains("downloads") {
            s.a.perform(card);
        }
        let l: Vec<Spot> = s.a.sections[g].l.iter().take(2).map(|i| Spot::Original(*i)).collect();
        for y in &l {
            s.a.set_focus(Action::Card(*y));
            s.click(Action::Card(*y));
        }
        s.shoot("5-downloads");
        r.check(s.a.selected_count() == n.min(2), "each downloaded file is its own change");
        s.a.perform(Action::SelectSection(Spot::Section(groups[0].0)));
        s.a.perform(Action::Review);
        s.shoot("4-review-cleanup");
        let p = s.a.dialog.as_ref().unwrap();
        let names: Vec<&str> = p.rows.iter().filter(|x| !x.section).map(|x| x.name.as_str()).collect();
        r.check(
            l.iter().all(|y| names.contains(&s.a.item(*y).unwrap().name.as_str())),
            "the review names every downloaded file to delete",
        );
        r.check(p.restore_point.is_none(), "no restore point question for cleanup only");
        let l: Vec<usize> = (0..s.a.items.len()).filter(|i| s.a.items[*i].selected).collect();
        let plan = s.a.plan(&l, false);
        r.check(
            plan["cleanup"].as_array().is_some_and(|a| a.is_empty()) && !plan.to_string().contains("Downloads"),
            "no file path goes to the administrator part",
        );
        s.press_keys(&[27]);
    }
    s.a.perform(Action::Unselect);
}

fn programs_page(r: &mut Report, s: &mut Stage) {
    s.a.perform(Action::Unselect);
    s.go("apps");
    let groups: Vec<(String, usize)> = s.a.sections.iter().map(|b| (b.name.clone(), b.l.len())).collect();
    r.check(
        groups.len() > 2 && groups.iter().map(|g| g.1).sum::<usize>() == s.a.base.len(),
        format!("the list is grouped: {groups:?}"),
    );
    let headers = s.a.visible.iter().filter(|y| matches!(y, Spot::Section(_))).count();
    r.check(
        headers == groups.len() && !s.a.frame.regions.iter().any(|b| matches!(b.e, Action::Card(Spot::Section(_)))),
        "headers are not clickable",
    );
    r.check(
        s.click(Action::Filter(2))
            && s.a.sections.iter().all(|b| b.l.iter().all(|i| s.a.items[*i].kind == "program"))
            && !s.rows().is_empty(),
        "the Programs filter shows programs only",
    );
    s.shoot("5-programs");
    let Some(p) =
        s.a.items.iter().filter_map(|k| k.desktop()).max_by_key(|p| (p.id.ends_with(":Steam"), p.size)).cloned()
    else {
        return r.write("  no installed program, skipped");
    };
    let y = s.row(p.name.trim()).unwrap();
    r.check(s.click(Action::Card(y)) && s.a.selected_count() == 1, format!("{} gets selected", p.name));
    s.shoot("5-program");
    r.check(s.a.details.info.len() >= 5, "program details are filled in");
    let second = s.a.items.iter().filter_map(|k| k.desktop()).find(|x| x.id != p.id && !x.system).cloned();
    if let Some(x) = &second {
        s.tick(x.name.trim());
    }
    let named = |s: &Stage| (s.a.review_label(), s.a.chosen_names());
    let n = 1 + second.is_some() as usize;
    r.check(
        named(s).0 == format!("Uninstall {n} app{}", if n > 1 { "s" } else { "" }) && named(s).1.contains(&p.name),
        format!("the button says what happens: {:?}", named(s)),
    );
    s.a.perform(Action::Review);
    s.shoot("4-review-program");
    let accept = |s: &Stage| s.a.dialog.as_ref().and_then(|p| p.accept.as_ref()).map(|x| x.0).unwrap_or_default();
    r.check(accept(s) == "Uninstall", format!("and so does the question: {}", accept(s)));
    let l: Vec<usize> = (0..s.a.items.len()).filter(|i| s.a.items[*i].selected).collect();
    let plan = s.a.plan(&l, false);
    r.check(
        l.iter()
            .filter(|i| s.a.items[**i].admin)
            .all(|i| plan["programs"].as_array().unwrap().iter().any(|x| *x == s.a.items[*i].id)),
        format!("the plan has {}", plan["programs"]),
    );
    s.press_keys(&[27]);
    s.a.perform(Action::Unselect);
    s.draw();
    let y = s.row(p.name.trim()).unwrap();
    s.a.set_focus(Action::Card(y));
    r.check(
        s.click(Action::DetailButton)
            && s.a.dialog.as_ref().is_some_and(|d| d.title == format!("Uninstall {}", p.name)),
        "one app can be uninstalled straight from the panel",
    );
    s.shoot("4-review-one");
    s.press_keys(&[27]);
    r.check(s.a.selected_count() == 0 && s.a.dialog.is_none(), "Esc leaves everything as it was");

    s.a.dialog = Some(Dialog {
        title: "Applying".into(),
        sub: "Removing Steam. If its own window opens, continue there.".into(),
        bar: Some((0, 2)),
        skippable: true,
        passed: Some(p.id.clone()),
        ..Default::default()
    });
    s.shoot("9-program-removing");
    r.check(s.a.frame.regions.iter().any(|b| b.e == Action::SkipWait), "there is a stop waiting button");
    let o = crate::programs::Env::real(None);
    let locate = |p: &crate::installed::Installed| {
        let trace = crate::leftovers::Trace::new(p);
        let l = crate::leftovers::lookup(&trace, &o);
        (trace, l)
    };
    s.a.leftover_list = vec![locate(&p)];
    s.a.ask_leftovers();
    s.shoot("6-leftovers");
    let sorted = |s: &Stage| s.a.dialog.as_ref().unwrap().rows.iter().map(|x| x.checked).collect::<Vec<_>>();
    let (first, with_warning) = (sorted(s), s.a.dialog.as_ref().unwrap().rows.iter().position(|x| x.risk > 0));
    let bucket = (1..first.len()).find(|i| !s.a.dialog.as_ref().unwrap().rows[*i].section).unwrap();
    s.a.set_focus(Action::SelectDialogRow(bucket));
    r.check(
        s.click(Action::SelectDialogRow(bucket)) && sorted(s)[bucket] != first[bucket],
        "pressing a row toggles it",
    );
    let footer = s.a.dialog.as_ref().unwrap().footer.clone();
    s.press_keys(&[32]);
    r.check(
        sorted(s) == first && s.a.dialog.as_ref().unwrap().footer != footer,
        "space toggles back and the total updates",
    );
    s.a.set_focus(Action::SelectDialogRow(0));
    s.draw();
    s.press_keys(&[32]);
    let one = sorted(s);
    s.press_keys(&[32]);
    let two = sorted(s);
    let without_warning = |l: &[Option<bool>], v: bool| {
        s.a.dialog
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .enumerate()
            .skip(1)
            .take_while(|(_, x)| !x.section)
            .filter(|(_, x)| x.risk == 0)
            .all(|(i, _)| l[i] == Some(v))
    };
    r.check(
        without_warning(&one, false) && without_warning(&two, true) && with_warning.is_none_or(|u| first[u] == two[u]),
        "a header selects its group but skips rows with a warning",
    );
    s.press_keys(&[40, 40, 35]);
    let last = first.len() - 1;
    let is_visible = s.a.frame.regions.iter().any(|b| b.e == Action::SelectDialogRow(last));
    r.check(
        s.a.frame.focus == Some(Action::SelectDialogRow(last)) && is_visible,
        "arrows walk the rows and End shows the last one",
    );
    s.press_keys(&[9]);
    r.check(s.a.frame.focus == Some(Action::Cancel), "Tab moves from the list to the buttons");
    s.press_keys(&[27]);
    r.check(s.a.dialog.is_none() && s.a.leftover_list.is_empty(), "Esc closes without deleting anything");
    if let Some(x) = &second {
        s.a.leftover_list = vec![locate(&p), locate(x)];
        s.a.ask_leftovers();
        s.size(860.0, 580.0, 1.0);
        s.shoot("8-narrow-leftovers");
        s.size(WIDTH, HEIGHT, 1.0);
        s.press_keys(&[27]);
    }
    s.go("overview");
}

pub fn uninstall(r: &mut Report, folder: &Path) {
    use crate::reg::{Key, RegValue, SZ};
    const NAME: &str = "RustDebloatTestGame";
    let key = format!("{}{NAME}", crate::programs::UNINSTALL);
    let hk = Key::hkcu;
    let place = folder.join(NAME);
    let data = PathBuf::from(expand_env("%LOCALAPPDATA%")).join(NAME);
    let setting = format!("Software\\{NAME}");
    let build = |kind: &str| {
        std::fs::create_dir_all(&place).unwrap();
        let _ = std::fs::remove_file(place.join("stop"));
        let _ = std::fs::copy(exe_path(), place.join("uninstall.exe"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("cache.bin"), vec![1u8; 3 << 20]).unwrap();
        hk().make(&setting).unwrap().write("Language", &RegValue::string(SZ, "tr")).unwrap();
        let k = hk().make(&key).unwrap();
        for (a, v) in [
            ("DisplayName", NAME.to_string()),
            ("Publisher", "Test".into()),
            ("InstallLocation", place.to_string_lossy().into()),
            (
                "UninstallString",
                format!(
                    "\"{}\" --selftest uninstaller {kind} \"{}\" \"{key}\"",
                    place.join("uninstall.exe").display(),
                    place.display()
                ),
            ),
        ] {
            k.write(a, &RegValue::string(SZ, &v)).unwrap();
        }
    };

    crate::selftest::open_journal(folder, "journal");

    std::fs::create_dir_all(&data).unwrap();
    let redirected = std::fs::canonicalize(&data).unwrap().to_string_lossy().contains("\\Packages\\");
    r.write(format!("  AppData is redirected: {redirected}"));
    let mut s = Stage::new(folder);
    let key_id = format!("program:cu:{NAME}");
    let _ = crate::scan::clear_removed(&key_id);
    let attempt = |s: &mut Stage, kind: &str| {
        build(kind);
        s.a.dialog = None;
        s.a.handle_message(Message::Scanned(ScanResult::run_scan()));
        s.a.perform(Action::Unselect);
        s.go("apps");
        let y = s.row(NAME).expect("the fake program is not listed");
        assert!(s.click(Action::Card(y)) && s.a.selected_count() == 1, "could not select");
        s.a.perform(Action::Review);
        s.draw();
        assert!(s.click(Action::Accept), "did not start");
    };
    let done = |a: &Ui| !a.busy() && a.dialog.is_some();
    let text = |s: &Stage| {
        s.a.dialog
            .as_ref()
            .map(|p| {
                format!(
                    "{} / {} / {}",
                    p.title,
                    p.sub,
                    p.rows.iter().map(|x| format!("{}: {}", x.name, x.sub)).collect::<Vec<_>>().join(" ; ")
                )
            })
            .unwrap_or_default()
    };

    attempt(&mut s, "cancel");
    s.wait_for(Duration::from_secs(20), done);
    s.shoot("k1-cancelled");
    r.check(
        s.a.leftover_list.is_empty() && text(&s).contains("still installed") && place.is_dir(),
        format!("no leftover question after cancelling: {}", text(&s)),
    );

    attempt(&mut s, "stuck");
    s.wait_for(Duration::from_secs(4), |a| a.dialog.as_ref().is_some_and(|p| p.passed.is_some()));
    std::thread::sleep(Duration::from_millis(400));
    s.shoot("k2-waiting");
    let was_pressed = s.click(Action::SkipWait);
    let sw = Instant::now();
    s.wait_for(Duration::from_secs(10), done);
    r.check(
        was_pressed && sw.elapsed() < Duration::from_secs(9) && text(&s).contains("You stopped waiting"),
        format!("a stuck uninstaller is left alone: {} ({} ms)", text(&s), sw.elapsed().as_millis()),
    );
    std::fs::write(place.join("stop"), "").unwrap();
    std::thread::sleep(Duration::from_millis(400));

    attempt(&mut s, "instant");
    s.wait_for(Duration::from_secs(20), done);
    s.shoot("k3-leftovers");
    let l: Vec<(String, Option<bool>)> =
        s.a.dialog.as_ref().unwrap().rows.iter().filter(|x| !x.section).map(|x| (x.name.clone(), x.checked)).collect();
    let how_many = if redirected { 2 } else { 3 };
    r.check(
        l.len() == how_many && l.iter().all(|x| x.1 == Some(true)) && place.is_dir() && data.is_dir(),
        format!("{how_many} leftovers are offered, none deleted yet: {l:?}"),
    );

    r.check(s.a.leftover_list[0].1.iter().all(|a| !a.admin), "the user's own folder needs no administrator");
    s.a.leftover_list[0].1.iter_mut().filter(|a| a.section() == 0).for_each(|a| a.admin = true);
    r.check(s.click(Action::Accept), "the deletion is confirmed");
    s.wait_for(Duration::from_secs(20), done);
    s.shoot("k4-result");
    let m = text(&s);
    r.check(
        m.starts_with(&format!("{NAME} removed"))
            && m.contains(&format!("{how_many} items deleted"))
            && m.contains(".reg"),
        format!("the result fits one dialog: {m}"),
    );
    r.check(
        !place.exists() && (redirected || !data.exists()) && hk().look(&setting).is_none() && hk().look(&key).is_none(),
        "folders and entries are gone",
    );
    if let Some(y) = m.split("Backup:").nth(1).and_then(|x| x.split(".reg").next()) {
        let y = PathBuf::from(format!("{y}.reg"));
        r.check(std::fs::remove_file(&y).is_ok(), format!("the backup is there: {}", y.display()));
    }
    s.a.perform(Action::Cancel);
    for p in crate::cleanup::content("trash").into_iter().filter(|p| p.name == NAME) {
        for y in &p.paths {
            crate::cleanup::delete_path("trash", y);
        }
    }

    s.go("history");
    let y = s.row(NAME).expect("not in the history");
    s.a.right_click(-1.0, -1.0);
    s.draw();
    s.shoot("k5-history");
    r.check(s.a.item(y).unwrap().button == Some("Find leftovers"), "the history has a Find leftovers button");
    s.a.perform(Action::CardButton(y));
    s.wait_for(Duration::from_secs(20), done);
    r.check(text(&s).contains("left nothing behind"), format!("it says so when nothing is left: {}", text(&s)));
    s.shoot("k6-clean");
    s.a.perform(Action::Cancel);
    std::fs::create_dir_all(&place).unwrap();
    let y = s.row(NAME).expect("not in the history");
    s.a.perform(Action::CardButton(y));
    s.wait_for(Duration::from_secs(20), done);
    r.check(
        s.a.leftover_list.len() == 1 && s.click(Action::Cancel) && s.a.dialog.is_none() && place.is_dir(),
        "a leftover found later stays after Leave them",
    );
    let _ = std::fs::remove_dir_all(&data);
    crate::scan::clear_removed(&key_id);
}

fn history(r: &mut Report, s: &mut Stage) {
    s.go("history");
    let all = s.rows().len();
    let undo = s.a.items.iter().filter(|k| k.button == Some("Undo")).count();
    r.check(s.click(Action::ClearHistory) && s.a.dialog.is_some() && s.rows().len() == all, "clearing asks first");
    s.shoot("2-history-clear");
    r.check(s.click(Action::Cancel) && s.rows().len() == all, format!("cancelling keeps all {all} entries"));
    s.click(Action::ClearHistory);
    r.check(s.click(Action::Accept) && s.rows().is_empty() && s.a.dialog.is_none(), "then the list is empty");
    s.shoot("2-history-empty");
    let left = s.a.items.iter().filter(|k| k.button == Some("Undo")).count();
    r.check(left == undo, format!("all {left} settings can still be undone on their pages"));
    let kept = Prefs::read().cleared;
    r.check(kept == s.a.prefs.cleared && !kept.is_empty(), "it is still empty the next time");
    let buttons = s.a.frame.regions.iter().any(|b| matches!(b.e, Action::ClearHistory | Action::Batch));
    r.check(!buttons, "an empty list has no buttons");
    s.a.prefs.cleared.pop();
    s.go("overview");
    s.go("history");
    r.check(s.rows().len() == 1, "a new entry shows up again");
    s.a.prefs.cleared.clear();
    s.a.prefs.write();
    r.check(Prefs::read().cleared.is_empty(), "the preference is gone too");
}

fn options(r: &mut Report, s: &mut Stage) {
    s.go("options");
    s.a.requests.clear();
    r.check(
        s.click(Action::Theme(4))
            && theme::selected() == 4
            && s.a.requests.iter().any(|i| matches!(i, Request::Appearance)),
        "picking a theme notifies the window",
    );
    r.check(s.click(Action::Size(1)) && s.a.prefs.size == 1, "a size can be picked");
    s.click(Action::Size(0));
    s.a.set_focus(Action::Theme(4));
    s.draw();
    s.press_keys(&[39]);
    r.check(theme::selected() == 5 && s.a.frame.focus == Some(Action::Theme(5)), "arrows walk the themes");
    r.check(Prefs::read().size == 0 && theme::selected() == 5, "preferences are kept");
    let in_review = |s: &mut Stage| {
        s.a.perform(Action::Preset(2));
        s.a.perform(Action::ReviewPreset);
        let n = s.a.dialog.as_ref().and_then(|p| p.restore_point);
        s.a.perform(Action::Cancel);
        n
    };
    let mut l = vec![];
    for i in [1, 2, 0] {
        s.go("options");
        s.a.set_focus(Action::SetRestoreMode(i));
        r.check(s.click(Action::SetRestoreMode(i)), "the restore point preference can be picked");
        l.push(in_review(s));
    }
    r.check(
        l == [Some(true), None, Some(false)] && s.a.prefs.restore_point == RestoreMode::Ask,
        format!("always, never, ask: {l:?}"),
    );
    for (i, t) in theme::THEMES.iter().enumerate() {
        theme::select(i);
        if !t.dark {
            for id in ["overview", "nvidia", "privacy", "cleanup", "options"] {
                s.go(id);
                s.shoot(&format!("t-{}-{id}", t.id));
            }
            s.a.perform(Action::Preset(2));
            s.a.perform(Action::ReviewPreset);
            s.shoot(&format!("t-{}-review", t.id));
            s.a.perform(Action::Cancel);
        } else {
            s.go("gaming");
            s.shoot(&format!("t-{}", t.id));
        }
    }
    theme::select(0);
    s.go("overview");
}

fn langs(r: &mut Report, s: &mut Stage) {
    s.size(WIDTH, HEIGHT, 1.0);
    s.a.perform(Action::Unselect);
    s.go("privacy");
    let y = s.rows().into_iter().find(|y| s.a.item(*y).unwrap().selectable).unwrap();
    s.a.perform(Action::SelectCard(y));
    let id = s.a.item(y).unwrap().id.clone();
    let with_icon = s.a.items.iter().filter(|k| k.image.is_some()).count();
    let count = s.a.items.len();
    s.go("options");
    let l = lang::listed();
    let names: Vec<&str> = l.iter().map(|n| lang::LANGS[*n].1).collect();
    r.check(names[0].starts_with("Az") && names[22].starts_with("Tü"), format!("the languages are in order {names:?}"));
    let opened = s.click(Action::Langs) && s.a.all_langs;
    s.shoot("5-languages");
    let shown = |s: &Stage, n: usize| s.a.frame.regions.iter().any(|b| b.e == Action::Lang(n));
    r.check(opened && shown(s, 0) && !shown(s, l[31]), "the list opens at the language in use");
    s.a.mouse(Some((s.a.frame.regions.iter().find(|b| b.e == Action::Langs).unwrap().k.x + 20.0, 300.0)));
    s.a.wheel(5000.0);
    s.draw();
    r.check(shown(s, l[31]) && s.a.scroll_overview.pos == 0.0, "the wheel moves the list and not the page");
    s.a.key_down(36, false, false);
    s.draw();
    r.check(s.a.frame.focus == Some(Action::Lang(l[0])) && shown(s, l[0]), "Home goes to the first language");
    s.a.key_down(27, false, false);
    s.draw();
    r.check(!s.a.all_langs && s.a.frame.focus == Some(Action::Langs), "Esc closes the list");
    for key in [13, 40, 13] {
        s.a.key_down(key, false, false);
        s.draw();
    }
    let after = l[l.iter().position(|n| *n == 0).unwrap() + 1];
    r.check(!s.a.all_langs && lang::selected() == after, "Enter, down and Enter pick the next language");
    s.a.perform(Action::Lang(0));
    s.a.perform(Action::Langs);
    s.draw();
    let title = s.a.frame.regions.iter().rfind(|b| b.e == Action::Langs).unwrap().k;
    s.a.press(title.right() - 40.0, title.bottom() - 10.0);
    s.a.release(title.right() - 40.0, title.bottom() - 10.0);
    r.check(!s.a.all_langs && lang::selected() == 0, "a click next to the list closes it");
    for (n, d) in lang::LANGS.iter().enumerate().skip(1) {
        s.go("options");
        if !s.a.all_langs {
            r.check(s.click(Action::Langs) && s.a.all_langs, "the languages open");
        }
        s.a.set_focus(Action::Lang(n));
        r.check(s.click(Action::Lang(n)) && lang::selected() == n, format!("{} gets selected", d.0));
        r.check(
            s.a.items.iter().filter(|k| k.selected).map(|k| &k.id).eq([&id])
                && s.a.items.len() == count
                && s.a.items.iter().filter(|k| k.image.is_some()).count() == with_icon,
            "selection and icons survive a language change",
        );
        lang::MISSING.lock().unwrap().clear();
        crate::render::WRITTEN.with(|y| y.borrow_mut().clear());
        for (height, extra) in [(WIDTH, ""), (900.0, "-narrow")] {
            s.size(height, HEIGHT, 1.0);
            for id in [
                "overview", "settings", "custom", "menu", "nvidia", "privacy", "gaming", "apps", "startup", "cleanup",
                "history", "options",
            ] {
                s.go(id);
                columns_fit(r, s, d.0);
                choices_fit(r, s, d.0);
                s.shoot(&format!("d-{}{extra}-{id}", d.0));
                let overflowing = (1..s.a.filters.len())
                    .filter(|i| {
                        s.a.base.iter().any(|k| (s.a.filters[*i].1)(&s.a.items[*k]))
                            && !s.a.frame.regions.iter().any(|b| b.e == Action::Filter(*i))
                    })
                    .count();
                r.check(overflowing == 0, format!("{}{extra} {id}: all filters fit", d.0));
            }
        }
        s.size(WIDTH, HEIGHT, 1.0);

        s.a.perform(Action::News);
        s.shoot(&format!("d-{}-news", d.0));
        s.a.perform(Action::Cancel);

        for id in [
            "menu",
            "taskbar",
            "start",
            "explorer",
            "desktop",
            "windows",
            "appearance",
            "input",
            "signin",
            "system",
            "apps",
            "startup",
            "cleanup",
            "history",
        ] {
            s.go(id);
            for y in s.a.visible.clone().into_iter().take(40) {
                s.a.set_focus(Action::Card(y));
                s.draw();
            }
        }
        s.go("overview");
        s.a.perform(Action::Preset(4));
        s.a.perform(Action::ReviewPreset);
        s.shoot(&format!("d-{}-review", d.0));
        s.a.perform(Action::Cancel);
        s.go("privacy");
        let y = s.rows().into_iter().find(|y| s.a.item(*y).unwrap().id == id).unwrap();
        if !s.a.item(y).unwrap().selected {
            s.a.perform(Action::SelectCard(y));
        }

        let names: Vec<String> =
            s.a.items
                .iter()
                .filter(|k| {
                    k.part.is_some()
                        || k.program.is_some()
                        || k.kind == "startup"
                        || k.app.as_ref().is_some_and(|a| a.definition.is_none())
                })
                .flat_map(|k| [k.name.clone(), k.desc.clone(), k.breaks.clone()])
                .collect();
        if matches!(d.0, "tr" | "az") {
            continue;
        }
        let remaining: Vec<String> = crate::render::WRITTEN.with(|y| {
            y.borrow()
                .iter()
                .filter(|m| {
                    m.contains(['ğ', 'ş', 'ı', 'İ', 'Ş', 'Ğ'])
                        && *m != lang::LANGS[1].1
                        && !names.iter().any(|a| !a.is_empty() && m.contains(a.as_str()))
                })
                .cloned()
                .collect()
        });
        r.check(remaining.is_empty(), format!("no Turkish left on {} screens {remaining:?}", d.0));

        let special = |m: &str| s.a.last.as_ref().unwrap().catalog.apps.iter().any(|u| u.name == m);
        let missing = lang::MISSING.lock().unwrap().iter().filter(|m| !special(m)).cloned().collect::<Vec<_>>();
        r.check(
            missing.is_empty(),
            format!("no untranslated text on {} screens {:?}", d.0, missing.iter().take(12).collect::<Vec<_>>()),
        );
    }
    s.a.perform(Action::Lang(0));
}

fn homes(s: &Stage, tab: &str) -> usize {
    let there = |c: &str| s.a.items.iter().any(|k| k.page == c && k.tab == tab);
    s.a.categories.iter().filter(|c| there(&c.id)).count()
}

fn customize(r: &mut Report, s: &mut Stage) {
    s.go("custom");
    s.shoot("5-custom");
    let l: Vec<&str> = s.a.sections.iter().map(|b| b.id.as_str()).collect();
    r.check(
        l.len() == homes(s, "custom") && l.first() == Some(&"menu") && l.len() > 7,
        format!("Customize opens with its own groups {l:?}"),
    );
    for id in ["menu", "taskbar", "start", "explorer", "desktop", "windows", "appearance", "input", "signin"] {
        s.go(id);
        s.shoot(&format!("5-custom-{id}"));
        r.check(s.a.page == "custom" && s.rows().len() > 3, format!("{id} has {} rows", s.rows().len()));
    }
    s.go("menu");
    let own = s.row("Your own programs in the menu");
    r.check(own.is_some_and(|y| s.click(Action::CardButton(y))), "your own programs are added from the same place");
    r.check(s.a.dialog.as_ref().is_some_and(|d| d.tool.is_some()), format!("in its window: {}", s.a.dialog.is_some()));
    s.a.perform(Action::Cancel);
    s.a.perform(Action::Unselect);
    s.go("custom");
    let wanted: HashSet<String> = s.a.items.iter().filter(|k| k.old_look()).map(|k| k.id.clone()).collect();
    if wanted.is_empty() {
        return r.write("  it already looks like Windows 10 here");
    }
    r.check(s.click(Action::Batch), format!("one button brings the Windows 10 look: {wanted:?}"));
    let chosen: HashSet<String> = s.a.items.iter().filter(|k| k.selected).map(|k| k.id.clone()).collect();
    r.check(chosen == wanted, format!("it selects just that: {chosen:?}"));
    s.shoot("5-custom-look");
    r.check(s.a.page_counts()[s.page_no("custom")].selected == wanted.len(), "the menu counts them");
    s.a.perform(Action::Unselect);
    r.check(s.click(Action::News), "the version in the menu can be pressed");
    s.shoot("5-news");
    let shown = s.a.dialog.as_ref().is_some_and(|d| d.rows.first().is_some_and(|k| k.name == crate::update::CURRENT));
    r.check(shown, "and tells what this version brought");
    s.a.perform(Action::Cancel);
}

fn different(s: &Stage) -> Vec<Spot> {
    let mut groups = std::collections::HashSet::new();
    let mut fits = |k: &Item| k.selectable && (k.group.is_empty() || groups.insert(k.group.clone()));
    s.rows().into_iter().filter(|y| fits(s.a.item(*y).unwrap())).take(4).collect()
}

fn on_a_new_pc(r: &mut Report, folder: &Path) {
    let mut result = ScanResult::run_scan().unwrap();
    for state in result.states.values_mut().filter(|x| **x != OpState::Absent) {
        *state = OpState::On;
    }
    let mut s = Stage::new(folder);
    s.a.handle_message(Message::Scanned(Ok(result)));
    s.go("taskbar");
    let l = different(&s);
    for y in &l {
        s.click(Action::SelectCard(*y));
    }
    let names: Vec<&str> = l.iter().map(|y| s.a.item(*y).unwrap().name.as_str()).collect();
    r.check(s.a.selected_count() == 4, format!("on a new PC {} of 4 are ticked: {names:?}", s.a.selected_count()));
    r.check(s.click(Action::Filter(4)) && s.rows().len() == 4, "the Selected filter shows the same four");
    s.shoot("9-new-pc");
}

pub fn snapshots(r: &mut Report, folder: &Path) {
    on_a_new_pc(r, folder);
    let sw = Instant::now();
    let mut s = Stage::new(folder);
    s.shoot("0-scan");

    let mut result = ScanResult::run_scan().unwrap();

    let edge = Program { id: "edge".into(), name: "Microsoft Edge".into(), risk: 2, admin: true, desc: "The browser itself goes. WebView2 stays, your bookmarks and passwords remain on disk.".into(), breaks: "Microsoft doesn't support this outside Europe. Links in Windows search and widgets won't open, and an update may bring Edge back.".into(), ..Default::default() };
    let blocker = "Your Desktop, Documents folder is inside OneDrive. Stop the backup in OneDrive settings first so your files go back to their place.";
    let onedrive = Program {
        id: "onedrive".into(),
        name: "OneDrive".into(),
        risk: 1,
        desc: "The sync app goes. Your OneDrive folder and its files stay.".into(),
        blocker: Some(blocker.into()),
        ..Default::default()
    };
    result.installed.retain(|p| p.desktop.is_some());
    result.installed.splice(0..0, [edge, onedrive]);
    result.journal.metrics = Some(serde_json::json!({ "startup": result.at_startup() + 4 }));
    let sample: Vec<_> =
        result.catalog.settings.iter().filter(|a| result.states.contains_key(&a.id)).take(5).cloned().collect();
    for (i, a) in sample.into_iter().enumerate() {
        let previous = a.ops.iter().map(|i| Previous { raw: i.raw.clone(), value: None, fresh: vec![] }).collect();
        result.journal.records.push(Record {
            id: a.id,
            name: a.name,
            kind: "setting".into(),
            sid: sid(),
            when: format!("2026-12-30 16:0{i}"),
            previous,
            ..Default::default()
        });
    }
    result.journal.records.push(Record {
        id: "Clipchamp.Clipchamp".into(),
        name: "Clipchamp".into(),
        kind: "app".into(),
        pfn: "x".into(),
        sid: sid(),
        when: "2026-12-30 16:09".into(),
        ..Default::default()
    });
    s.a.handle_message(Message::Scanned(Ok(result)));
    s.draw();
    r.write(format!("scan and first screen {} ms", sw.elapsed().as_millis()));
    let arrived = |k: &Item| k.kind == "feature" || !k.wait_images && !k.measuring;
    let presets = |a: &Ui| a.items.iter().all(arrived) && a.to_free().is_some();
    s.wait_for(Duration::from_secs(25), presets);
    r.write(format!("icons and sizes {} ms", sw.elapsed().as_millis()));
    r.check(presets(&s.a), "all icons, sizes and cleanup contents arrived");
    r.check(
        s.a.items.iter().filter_map(|k| k.app.as_ref()).all(|a| !a.folder.to_string_lossy().contains("_split.")),
        "apps come with their main package folder",
    );
    let (with_icon, without_icon) = (
        s.a.items.iter().filter(|k| k.image.is_some()).count(),
        s.a.items.iter().filter(|k| k.image.is_none() && (k.app.is_some() || k.startup.is_some())).count(),
    );
    r.write(format!("  rows with a real icon {with_icon}, without {without_icon}"));
    s.shoot("1-overview");

    for id in ["settings", "privacy", "gaming", "apps", "startup", "cleanup", "history", "options"] {
        s.go(id);
        s.shoot(&format!("2-{id}"));
    }

    s.go("settings");
    r.check(
        s.rows().is_empty() && s.a.sections.len() == homes(&s, "settings"),
        format!("Settings opens with {} closed categories", s.a.sections.len()),
    );
    customize(r, &mut s);
    s.go("settings");
    let last = s.section("network");
    s.a.set_focus(last);
    s.draw();
    r.check(s.click(last) && !s.rows().is_empty(), "the last category opens on click");
    let l = s.rows();
    r.check(
        l.iter().all(|y| s.a.frame.regions.iter().any(|b| b.e == Action::Card(*y) && b.k.bottom() <= s.height)),
        "the opened rows scroll into view",
    );
    s.a.set_focus(last);
    s.draw();
    r.check(s.click(last) && s.rows().is_empty(), "a second press closes it");
    let g = s.section("privacy");
    s.a.set_focus(g);
    s.draw();
    s.click(g);
    let suggestion = s.a.section_direct(0);
    let title = |s: &Stage| s.a.dialog.as_ref().map(|p| p.title.clone()).unwrap_or_default();
    r.check(
        s.click(Action::DetailButton) && title(&s) == s.a.label_of(&suggestion) && !suggestion.is_empty(),
        format!("the panel offers the recommended ones at once: {}", title(&s)),
    );
    s.shoot("2-category-direct");
    r.check(s.click(Action::Cancel) && s.a.selected_count() == 0, "cancelling it selects nothing");

    s.go("taskbar");
    let to_select = different(&s);
    let last = *to_select.last().unwrap();
    r.check(
        s.click(Action::Card(last)) && s.a.active == Some(last) && s.a.selected_count() == 1,
        "pressing a row selects it and opens its details",
    );
    r.check(s.click(Action::Card(last)) && s.a.selected_count() == 0, "pressing it again unselects it");
    let k = s.a.frame.regions.iter().find(|b| b.e == Action::Card(to_select[0])).unwrap().k;
    s.a.right_click(k.x + k.w * 0.5, k.y + 9.0);
    r.check(
        s.a.active == Some(to_select[0]) && s.a.selected_count() == 0,
        "a right click opens details without selecting",
    );
    s.a.right_click(k.x + k.w * 0.5, k.y + 9.0);
    let already_applied = s.a.visible.iter().copied().find(|y| s.a.item(*y).is_some_and(|k| k.applied && !k.turnable));
    if let Some(y) = already_applied {
        s.a.set_focus(Action::Card(y));
        r.check(
            s.click(Action::Card(y)) && s.a.selected_count() == 0 && s.a.active == Some(y),
            "pressing a row that can't be undone only opens its details",
        );
    }
    s.a.set_focus(Action::Card(last));
    s.a.right_click(k.x, 0.0);
    r.check(!s.a.details.ops.is_empty() && !s.a.details.info.is_empty(), "details list the values that will change");
    s.shoot("3-details");
    r.check(s.click(Action::ToggleTechnical) && s.a.technical_open, "technical details open");
    s.shoot("3-technical");
    s.click(Action::ToggleTechnical);
    for y in &to_select {
        s.click(Action::SelectCard(*y));
    }
    r.check(s.a.selected_count() == to_select.len(), format!("{} checkboxes ticked by clicking", to_select.len()));
    s.shoot("3-selected");
    let offered = |s: &Stage| s.a.frame.regions.iter().any(|b| b.e == Action::DetailButton);
    r.check(!offered(&s), "with a selection only the button at the bottom is left");
    r.check(s.click(Action::Filter(4)) && s.rows().len() == to_select.len(), "the Selected filter");
    r.check(
        s.click(Action::Unselect) && s.a.selected_count() == 0 && s.a.filter_no == 0,
        "Clear selection returns to the full list",
    );
    r.check(s.click(Action::Page(s.page_no("cleanup"))) && s.a.page == "cleanup", "the menu switches pages");
    s.click(Action::Page(s.page_no("settings")));
    r.check(
        s.click(Action::Filter(1)) && s.rows().iter().all(|y| s.a.item(*y).unwrap().recommended()),
        "the Recommended filter",
    );
    r.check(s.click(Action::Batch) && s.a.selected_count() == s.rows().len(), "select recommended");
    r.check(
        s.click(Action::Filter(2))
            && s.rows().len() > 10
            && s.rows().iter().all(|y| !s.a.item(*y).unwrap().benefit.is_empty()),
        "the Speeds up filter, all of them say what they are for",
    );
    s.shoot("3-speed");
    s.a.perform(Action::Filter(1));
    s.draw();
    s.shoot("3-recommended");
    s.a.perform(Action::Unselect);

    s.go("explorer");
    s.tick("Open Explorer to This PC");
    let before = s.a.selected_count();
    s.tick("Open Explorer to Downloads");
    r.check(before == 1 && s.a.selected_count() == 1, "two conflicting settings are never selected together");
    r.check(s.a.details.info.iter().any(|b| b.0 == "Replaces"), "the panel names the conflicting setting");
    s.tick("Open Explorer to Downloads");
    r.check(s.a.selected_count() == 0, "a second click unselects");
    s.go("apps");
    r.check(
        s.tick("OneDrive") && s.a.selected_count() == 0 && s.a.dialog.is_some(),
        "pressing a blocked program's lock shows why",
    );
    s.shoot("5-blocked");
    let beneath = s.a.frame.regions.iter().any(|b| matches!(b.e, Action::Card(_) | Action::Page(_)));
    r.check(!beneath, "nothing beneath the review dialog is clickable");
    r.check(s.click(Action::Cancel) && s.a.dialog.is_none(), "the close button");

    let sizes = |s: &Stage| s.rows().iter().map(|y| s.a.item(*y).unwrap().size).collect::<Vec<_>>();
    let column = |s: &Stage, x: Column| s.a.columns.iter().position(|y| *y == x).unwrap() + 1;
    let n = column(&s, Column::Size);
    let first = s.a.visible.clone();
    r.check(
        s.click(Action::Column(n)) && sizes(&s).is_sorted_by(|a, b| a >= b),
        "the size column sorts large to small",
    );
    s.shoot("2-apps-size");
    r.check(s.click(Action::Column(n)) && sizes(&s).is_sorted(), "a second press sorts small to large");
    r.check(s.click(Action::Column(n)) && s.a.visible == first, "a third press restores the first order");
    r.check(
        s.click(Action::Column(0))
            && s.rows()
                .windows(2)
                .all(|w| sort_by_name(&s.a.item(w[0]).unwrap().name, &s.a.item(w[1]).unwrap().name).is_le()),
        "sort by name",
    );

    s.go("privacy");
    s.a.frame.focus = None;
    let mut seen = vec![];
    for _ in 0..60 {
        s.press_keys(&[9]);
        let o = s.a.frame.focus.unwrap();
        if seen.contains(&o) {
            break;
        }
        let b = s.a.frame.regions.iter().find(|b| b.e == o).map(|b| b.k);
        if b.is_none_or(|k| k.y < 0.0 || k.bottom() > s.height) {
            r.check(false, format!("focus is off screen: {o:?}"));
        }
        seen.push(o);
    }
    s.a.set_focus(Action::Page(s.a.page_order()));
    let shows = |e: fn(&Action) -> bool| seen.iter().filter(|x| e(x)).count() == 1;
    r.check(
        shows(|e| matches!(e, Action::Page(_)))
            && shows(|e| matches!(e, Action::Card(_)))
            && shows(|e| matches!(e, Action::Filter(_))),
        format!("Tab cycles through {} stops, menu, filters and list are one stop each", seen.len()),
    );
    let l = s.rows();
    s.a.set_focus(Action::Card(l[0]));
    s.draw();
    s.press_keys(&[40, 40]);
    r.check(s.a.active == Some(l[2]), "the down arrow walks row by row");
    let checked = l.iter().position(|y| s.a.item(*y).unwrap().selectable).unwrap();
    s.a.set_focus(Action::Card(l[checked]));
    s.draw();
    s.press_keys(&[32]);
    r.check(s.a.selected_count() == 1 && s.a.item(l[checked]).unwrap().selected, "space ticks");
    s.shoot("3-focus");
    s.press_keys(&[32, 35]);
    r.check(s.a.selected_count() == 0 && s.a.active == s.a.visible.last().copied(), "End goes to the last row");

    let b = s.section("privacy");
    s.a.set_focus(b);
    s.draw();
    s.press_keys(&[37]);
    let closed = s.rows().is_empty();
    s.press_keys(&[39]);
    let is_open = !s.rows().is_empty();
    s.press_keys(&[32]);
    r.check(
        closed && is_open && s.rows().is_empty() && s.a.frame.focus == Some(b),
        "a category opens and closes by keyboard and keeps focus",
    );
    s.press_keys(&[32, 35]);

    s.a.scroll_list.go(0.0);
    s.draw();
    r.check(
        s.a.frame.regions.iter().any(|b| Some(b.e) == s.a.active.map(Action::Card)),
        "the active row stays in the Tab order when scrolled away",
    );
    s.a.set_focus(Action::Page(s.a.page_order()));
    s.draw();
    s.press_keys(&[40]);
    r.check(
        s.a.page == s.a.pages[s.page_no("settings") + 1].id && matches!(s.a.frame.focus, Some(Action::Page(_))),
        "the down arrow in the menu goes to the next page",
    );

    let mut durations = vec![];
    for id in ["overview", "settings", "privacy", "apps", "system", "service", "startup", "overview", "system"] {
        let sw = Instant::now();
        s.go(id);
        durations.push(format!("{id} {:.1} ms", sw.elapsed().as_secs_f32() * 1000.0));
    }
    r.write(format!("  page switch: {}", durations.join(", ")));

    s.go("overview");
    r.check(
        s.click(Action::Shortcut(s.page_no("cleanup"))) && s.a.page == "cleanup",
        "a status row on Home opens its page",
    );
    s.go("overview");
    r.check(
        s.click(Action::Preset(4))
            && s.click(Action::SelectPreset)
            && s.a.page == "settings"
            && s.a.selected_count() > 20
            && s.a.dialog.is_none(),
        "Pick one by one selects and opens the list",
    );
    r.check(
        !s.rows().is_empty() && s.rows().iter().all(|y| s.a.item(*y).unwrap().selected),
        "only selected ones are open",
    );
    s.shoot("3-preset-in-list");
    s.a.perform(Action::Unselect);
    s.go("overview");
    r.check(
        s.click(Action::Preset(2)) && s.click(Action::ReviewPreset) && s.a.dialog.is_some(),
        "the Apply button on Home opens the review",
    );
    s.shoot("4-review");
    let order: Vec<Action> =
        s.a.frame
            .regions
            .iter()
            .map(|b| b.e)
            .filter(|e| matches!(e, Action::RestoreMode(_) | Action::Cancel | Action::Accept))
            .collect();
    r.check(
        order.first().is_some_and(|e| matches!(e, Action::RestoreMode(_)))
            && order.ends_with(&[Action::Cancel, Action::Accept]),
        format!("Tab goes left to right in the review {order:?}"),
    );
    let restore_point = |s: &Stage| s.a.dialog.as_ref().and_then(|p| p.restore_point);
    r.check(restore_point(&s) == Some(false), "the restore point is asked about, never made silently");
    r.check(s.click(Action::RestoreMode(true)) && restore_point(&s) == Some(true), "Yes makes one");
    s.shoot("4-review-point");

    let l: Vec<usize> = (0..s.a.items.len()).filter(|i| s.a.items[*i].selected).collect();
    let plan = s.a.plan(&l, true);
    let tally = |name: &str| plan[name].as_array().map(|a| a.len()).unwrap_or(0);
    let clean = l.iter().filter(|i| s.a.items[**i].kind == "cleanup").count();
    r.check(
        tally("settings") + tally("apps") + tally("programs") + tally("cleanup") == l.len() && clean == 0,
        format!("the plan has {} settings, {} apps, {} in total", tally("settings"), tally("apps"), l.len()),
    );
    r.check(
        s.a.dialog.as_ref().unwrap().rows.iter().filter(|x| !x.section).count() == l.len(),
        "the review lists all of them",
    );
    r.check(!plan.to_string().contains("\"ms-") && plan["restore_point"] == true, "the plan asks for a restore point");
    s.a.wheel(1e6);
    s.shoot("4-review-end");
    s.press_keys(&[27]);
    r.check(s.a.dialog.is_none() && s.a.selected_count() == 0, "cancelling from Home clears the selection");

    history(r, &mut s);
    startup_page(r, &mut s);
    programs_page(r, &mut s);
    cleanup_page(r, &mut s);
    options(r, &mut s);

    s.a.search_changed("telemetry".into());
    s.shoot("6-search");
    r.check(
        !s.rows().is_empty() && !s.a.sections.is_empty(),
        format!("searching telemetry gives {} results in categories", s.rows().len()),
    );
    s.a.search_changed("PRIVACY".into());
    let n = s.a.visible.len();
    s.a.search_changed("privacy".into());
    r.check(n == s.a.visible.len(), "search ignores case");
    let mut finds = |q: &str| {
        s.a.search_changed(q.into());
        s.rows()
    };
    r.check(
        !finds("taskbar search").is_empty() && finds("taskbar search") == finds("search  TASKBAR"),
        "word order does not matter",
    );
    s.a.perform(Action::Lang(1));
    let mut finds = |q: &str| {
        s.a.search_changed(q.into());
        s.rows()
    };
    let words = ["Taskbar", "Startup", "Privacy"].map(lang::text);
    let plain = words.clone().map(|w| crate::common::fold(&w));
    let results: Vec<(usize, usize)> =
        words.iter().zip(&plain).map(|(a, b)| (finds(a).len(), finds(b).len())).collect();
    r.check(
        results.iter().all(|(a, b)| a == b) && results[0].0 > 5 && plain[0].is_ascii() && !words[0].is_ascii(),
        format!("Turkish letters are optional in the search: {results:?}"),
    );
    s.shoot("6-search-plain");
    s.a.perform(Action::Lang(0));
    s.a.search_changed("AllowTelemetry".into());
    r.check(!s.rows().is_empty(), "registry names are searchable");
    s.a.search_changed("zzzz".into());
    s.shoot("6-empty");
    s.press_keys(&[27]);
    r.check(s.a.search.is_empty(), "Esc clears the search");

    let row = |name: &str, sub: &str, succeeded: bool| Row {
        name: name.into(),
        sub: sub.into(),
        risk: if succeeded { 0 } else { 2 },
        mark: Some(succeeded),
        ..Default::default()
    };
    let log = || {
        vec![
            row("Clipchamp", "Windows didn't remove it", false),
            row("Widgets", "Access is denied.", false),
            row("Temporary files", "11.9 GB freed", true),
            row("Telemetriyi en aza indir", "", true),
            row("Turn off the advertising ID", "", true),
        ]
    };
    s.a.dialog = Some(Dialog {
        title: "Applying".into(),
        sub: "Removing Clipchamp".into(),
        bar: Some((37, 90)),
        rows: log(),
        ..Default::default()
    });
    s.shoot("9-progress");
    s.a.dialog = Some(Dialog {
        title: "88 done, 2 failed".into(),
        sub: "Explorer must restart for the taskbar changes, open folders will close.".into(),
        rows: log(),
        accept: Some(("Restart Explorer", Later::Close)),
        cancel: Some(("Later", Later::Close)),
        ..Default::default()
    });
    s.shoot("9-result");
    s.a.dialog = None;

    for (name, width, height, scale) in
        [("7-wide", 1920.0, 1040.0, 0.0), ("8-narrow", 860.0, 580.0, 1.0), ("8-scaled", 1240.0, 780.0, 1.5)]
    {
        let real = crate::prefs::zoom(0, width, height);
        if scale == 0.0 {
            s.size(width / real, height / real, real)
        } else {
            s.size(width, height, scale)
        }
        s.go("overview");
        s.shoot(&format!("{name}-overview"));
        s.go("privacy");
        s.shoot(&format!("{name}-list"));
        s.go("startup");
        s.shoot(&format!("{name}-startup"));
    }

    s.size(860.0, 580.0, 1.0);
    s.go("privacy");
    let y = s.rows().into_iter().find(|y| !s.a.item(*y).unwrap().breaks.is_empty()).unwrap();
    s.a.set_focus(Action::Card(y));
    s.draw();
    s.a.frame.hint_open = s.a.frame.hint_candidate();
    r.check(s.a.frame.hint_open == Some(Action::Card(y)), "descriptions move to the hint in a narrow window");
    s.shoot("8-narrow-hint");
    s.go("overview");
    s.a.perform(Action::Preset(4));
    s.a.perform(Action::ReviewPreset);
    s.shoot("8-narrow-review");
    s.a.dialog = None;

    langs(r, &mut s);
    s.a.perform(Action::Unselect);

    for (width, height, scale) in [(WIDTH, HEIGHT, 1.0), (1920.0, 1040.0, 1.0), (1920.0, 1040.0, 2.0)] {
        s.size(width, height, scale);
        s.go("settings");
        s.a.perform(Action::Filter(1));
        let mut l: Vec<f32> = (0..40)
            .map(|i| {
                s.a.wheel(if i < 20 { 60.0 } else { -60.0 });
                s.a.step(0.016);
                let sw = Instant::now();
                s.a.draw(s.width, s.height);
                sw.elapsed().as_secs_f32() * 1000.0
            })
            .collect();
        l.sort_by(f32::total_cmp);
        r.write(format!(
            "  frame {}x{}: median {:.1} ms, longest {:.1} ms",
            width * scale,
            height * scale,
            l[20],
            l[39]
        ));
    }
}
