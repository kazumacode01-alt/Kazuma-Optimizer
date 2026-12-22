//! Карточки настроек: списки разделов, поиск, «Вернуть как было» и подтверждение перед применением.

use super::*;

impl App {
    /// Программа, без которой пункт не работает, если она ещё не скачана.
    pub(super) fn missing_app(&self, t: &Tweak) -> Option<&'static downloads::App> {
        let app = downloads::APPS.iter().find(|a| Some(a.id) == t.app)?;
        (!self.tools.have(app)).then_some(app)
    }

    /// Применить вариант с подтверждением, если пункт снижает защиту, необратим или ему нужна программа.
    pub(super) fn ask_or_apply(&mut self, t: &Tweak, choice: Option<&'static str>) {
        let missing = self.missing_app(t).filter(|_| !self.read_only);
        let needs_ask = t.irreversible || missing.is_some() || t.lowers_security && choice != Some("open") || self.read_only && !matches!(t.id, "tool.sound" | "sec.defender");
        if !needs_ask {
            self.start(Job::Apply(vec![(t.id, choice)]));
            return;
        }
        if let Some(app) = missing {
            self.confirm = Some(Confirm::Apply {
                title: format!("Нужна программа {}", app.name),
                body: format!("Без неё пункт «{}» не работает. Программа скачается в папку MyProgramsEXE рядом с Kazuma Optimizer и сразу откроется.", t.title),
                button: "Скачать",
                list: vec![(t.id, choice)],
                downloads: vec![app.id],
            });
            return;
        }
        let title = if self.read_only { "Нужны права администратора".to_string() } else { format!("{}?", t.title) };
        let label = choice.and_then(|k| t.choice(k)).map_or(t.title, |ch| ch.label);
        let body = match () {
            () if self.read_only => "Действие доступно при запуске от имени администратора.".to_string(),
            () if choice == Some("safeboot") => {
                format!("{label}. Перезагрузка через 5 секунд. После входа в Windows программа откроется на карточке «Защитник Windows».\n\nЕсли вы входите по ПИН-коду, подготовьте пароль учётной записи: в безопасном режиме ПИН-код может не сработать.")
            }
            () if choice == Some("normal") => format!("{label}. Перезагрузка через 5 секунд."),
            () if t.irreversible => format!("{label}. Для возврата приложения потребуется повторная установка."),
            () if matches!(choice, Some("disable" | "enable")) && t.id == "sec.defender" => format!("{label}. Изменения вступят в силу после перезагрузки."),
            () => format!("{label}."),
        };
        self.confirm = Some(Confirm::Apply { title, body, button: if self.read_only { "Понятно" } else { "Выполнить" }, list: if self.read_only { vec![] } else { vec![(t.id, choice)] }, downloads: vec![] });
    }

    pub(super) fn search_results(&mut self, ui: &mut Ui) {
        let q = self.search.trim().to_lowercase();
        let hit = |t: &Tweak| [t.title, t.summary, t.details, t.id].iter().any(|s| s.to_lowercase().contains(&q));
        let list: Vec<Tweak> = self.tweaks.iter().filter(|t| hit(t)).cloned().collect();
        ui.label(text(format!("Найдено: {}", list.len()), 13.5, DIM));
        if list.is_empty() {
            theme::empty(ui, icon::SEARCH, "Ничего не найдено", &format!("По запросу «{}» нет настроек.", self.search.trim()));
        }
        let mut last = None;
        for t in &list {
            if last != Some(t.section) {
                ui.add_space(2.0);
                ui.label(text(t.section.title(), 12.5, ACCENT));
                last = Some(t.section);
            }
            self.tweak_card(ui, t);
        }
    }

    pub(super) fn list(&mut self, ui: &mut Ui, section: Section) {
        // Инструменты открываются из бокового меню: в разделе их карточки повторяли бы его
        let list: Vec<Tweak> = self.tweaks.iter().filter(|t| t.section == section && !matches!(t.kind, Kind::Page(_))).cloned().collect();
        let count = |f: Filter| list.iter().filter(|t| self.matches(t, f)).count();
        let items = vec![
            ("Все".to_string(), list.len()),
            ("Включено".to_string(), count(Filter::On)),
            ("Не включено".to_string(), count(Filter::Off)),
            ("Частично".to_string(), count(Filter::Partial)),
        ];
        let filters = [Filter::All, Filter::On, Filter::Off, Filter::Partial];
        let current = filters.iter().position(|f| *f == self.filter).unwrap_or(0);
        ui.horizontal(|ui| {
            if let Some(i) = theme::segmented(ui, &items, current) {
                self.filter = filters[i];
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (done, total) = self.counts(Some(section));
                if total > 0 {
                    theme::bar(ui, done as f32 / total as f32, OK, 120.0);
                    ui.label(text(format!("включено {done} из {total}"), 12.5, DIM));
                }
            });
        });
        ui.add(egui::Label::new(text(section.blurb(), 13.0, FAINT)).wrap());
        if section == Section::Security {
            let mut go = false;
            strip(ui, INFO, icon::SHIELD, "Подробное состояние Защитника, Центра обновления, драйверов и брандмауэра — на отдельной странице.", |ui| {
                go = theme::button(ui, "Защита и обновления", true).clicked();
            });
            if go {
                self.go(Page::Security);
            }
        }
        let shown: Vec<Tweak> = list.iter().filter(|t| self.matches(t, self.filter)).cloned().collect();
        if shown.is_empty() {
            theme::empty(ui, icon::FILTER, "Пусто", "В этом отборе нет пунктов.");
        }
        for t in &shown {
            self.tweak_card(ui, t);
        }
    }

    fn matches(&self, t: &Tweak, f: Filter) -> bool {
        let st = self.state(t);
        match f {
            Filter::All => true,
            Filter::On => st == State::Applied,
            Filter::Off => t.is_tweak() && st == State::Default,
            Filter::Partial => st == State::Partial,
        }
    }

    pub(super) fn applied(&mut self, ui: &mut Ui) {
        let saved = self.saved();
        if saved.is_empty() {
            theme::empty(ui, icon::UNDO, "Пока ничего не менялось", "Перед первым изменением каждого пункта программа сохраняет исходные значения: реестр, службы, задачи, загрузчик и файлы.");
            return;
        }
        let locked = self.locked();
        ui.horizontal(|ui| {
            ui.label(text(format!("Сохранено пунктов: {}. Исходные значения записаны до первого изменения каждого из них.", saved.len()), 13.5, DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(ui, icon::UNDO, "Вернуть всё", !locked).clicked() {
                    self.confirm = Some(Confirm::RevertAll(self.revert_order()));
                }
            });
        });
        let mut one = None;
        let mut open = None;
        card(ui, |ui| {
            for (i, id) in saved.iter().enumerate() {
                let v = &self.views[id];
                let Some(s) = &v.saved else { continue };
                if i > 0 {
                    separator(ui);
                }
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                    let section = self.tweak(id).map_or(Section::Game, |t| t.section);
                    theme::icon_disc(ui.painter(), rect.center(), 16.0, section_icon(section), status_color(v.status.state));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal(|ui| {
                            ui.label(text(self.title(id), 14.0, TEXT));
                            status_pill(ui, &v.status);
                        });
                        let what = s.summary();
                        ui.label(text(format!("изменено {}{}", when(Some(&s.at)), if what.is_empty() { String::new() } else { format!(" · сохранено — {what}") }), 12.0, FAINT));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::button(ui, "Вернуть", !locked).clicked() {
                            one = Some(*id);
                        }
                        if theme::link(ui, "Открыть").clicked() {
                            open = Some(*id);
                        }
                    });
                });
            }
        });
        if let Some(id) = one {
            self.start(Job::Revert(vec![id]));
        }
        if let Some(id) = open {
            match self.tweak(id).map(|t| t.kind) {
                Some(Kind::Page(tool)) => self.go(Page::Tool(tool)),
                _ => self.expand(id),
            }
        }
    }

    pub(super) fn tweak_card(&mut self, ui: &mut Ui, t: &Tweak) {
        let Some(v) = self.views.get(t.id) else { return };
        let status = &v.status;
        let usable = status.state != State::Unavailable;
        let enabled = usable && !self.locked();
        let open = self.open == Some(t.id);
        let mut job = None;
        let mut nav = None;
        let mut ask = None;
        let mut toggle_open = false;

        let hover_id = egui::Id::unique((t.id, "hover"));
        let hovered = ui.ctx().data(|d| d.get_temp::<bool>(hover_id)).unwrap_or(false);
        let accent = match status.state {
            State::Applied => Some(OK),
            State::Partial => Some(WARN),
            _ => None,
        };
        let frame = Frame::new().fill(if hovered && !open { CARD_HOVER } else { CARD }).corner_radius(14.0).stroke(Stroke::new(1.0, if open { tint(ACCENT, 0.5) } else { LINE }));
        frame.show(ui, |ui| {
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::click());
            ui.ctx().data_mut(|d| d.insert_temp(hover_id, r.hovered()));
            if self.scroll_to == Some(t.id) {
                r.scroll_to_me(Some(Align::TOP));
            }
            toggle_open = r.clicked();
            let color = if usable { TEXT } else { FAINT };
            let control = if t.is_tweak() {
                Rect::from_center_size(pos2(rect.right() - 62.0, rect.center().y), vec2(44.0, 24.0))
            } else {
                Rect::from_center_size(pos2(rect.right() - 92.0, rect.center().y), vec2(108.0, 32.0))
            };
            let (glyph, scol) = status_look(status.state);
            let p = ui.painter();
            // Плашка статуса справа
            let galley = p.layout_no_wrap(status.text.clone(), theme::semibold(12.0), scol);
            let pw = galley.size().x + 32.0;
            let prect = Rect::from_min_size(pos2(control.left() - 14.0 - pw, rect.center().y - 12.0), vec2(pw, 24.0));
            p.rect_filled(prect, 12.0, tint(scol, 0.13));
            match glyph {
                Some(g) => {
                    p.text(pos2(prect.left() + 13.0, prect.center().y), Align2::CENTER_CENTER, g, theme::icons(10.0), scol);
                }
                None => {
                    p.circle_filled(pos2(prect.left() + 13.0, prect.center().y), 3.5, scol);
                }
            }
            p.galley(pos2(prect.left() + 23.0, prect.center().y - galley.size().y / 2.0), galley, scol);
            let clipped = p.with_clip_rect(rect.with_max_x(prect.left() - 12.0));
            let lead = match t.kind {
                Kind::Page(_) => Some(icon::OPEN),
                Kind::Action => Some(icon::PLAY),
                Kind::Tweak => None,
            };
            let x0 = rect.left() + 20.0;
            if let Some(c) = accent {
                p.rect_filled(Rect::from_min_size(pos2(rect.left() + 1.0, rect.top() + 14.0), vec2(3.0, rect.height() - 28.0)), 2.0, c);
            }
            let tx = if let Some(g) = lead {
                clipped.text(pos2(x0 + 6.0, rect.center().y), Align2::CENTER_CENTER, g, theme::icons(14.0), ACCENT);
                x0 + 26.0
            } else {
                x0
            };
            clipped.text(pos2(tx, rect.center().y - 11.0), Align2::LEFT_CENTER, t.title, theme::semibold(14.5), color);
            clipped.text(pos2(tx, rect.center().y + 11.0), Align2::LEFT_CENTER, t.summary, FontId::proportional(12.5), DIM);
            p.text(pos2(rect.right() - 17.0, rect.center().y), Align2::CENTER_CENTER, if open { icon::UP } else { icon::DOWN }, theme::icons(10.5), FAINT);
            match t.kind {
                Kind::Tweak => {
                    let on = status.state == State::Applied;
                    if theme::switch(ui, control, ui.make_persistent_id((t.id, "switch")), on, status.state == State::Partial, enabled, t.title) {
                        job = Some(if on { Job::Revert(vec![t.id]) } else { Job::Apply(vec![(t.id, None)]) });
                    }
                }
                Kind::Page(tool) => {
                    if ui.put(control, egui::Button::new(text("Открыть", 13.0, TEXT)).corner_radius(egui::CornerRadius::same(9))).clicked() {
                        nav = Some(Page::Tool(tool));
                    }
                }
                Kind::Action => {
                    let c = t.recommended_for(&self.sys);
                    let short = c.and_then(|k| t.choice(k)).map_or("Выполнить", |c| c.short);
                    if ui.put(control, egui::Button::new(text(capitalize(short), 13.0, TEXT)).corner_radius(egui::CornerRadius::same(9))).clicked() && usable && self.busy.is_none() {
                        ask = Some(c);
                    }
                }
            }
            r.on_hover_cursor(CursorIcon::PointingHand);

            if open {
                Frame::new().inner_margin(Margin { left: 20, right: 20, top: 0, bottom: 18 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    separator(ui);
                    ui.add(egui::Label::new(text(t.details, 13.5, TEXT)).wrap());
                    if let Some(n) = &v.note {
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new(icon::INFO).font(theme::icons(12.0)).color(ACCENT));
                            ui.add(egui::Label::new(text(n, 13.0, ACCENT)).wrap());
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        if t.is_tweak() {
                            let (name, c) = match t.impact {
                                Impact::High => ("заметно в игре", OK),
                                Impact::Medium => ("среднее влияние", INFO),
                                Impact::Low => ("небольшое влияние", DIM),
                            };
                            chip(ui, name, c);
                        }
                        if t.reboot {
                            chip(ui, "после перезагрузки", WARN);
                        }
                        if t.restart_explorer {
                            chip(ui, "после перезапуска Проводника", INFO);
                        }
                        if t.irreversible {
                            chip(ui, "без отката", FAINT);
                        }
                    });
                    match t.kind {
                        Kind::Tweak if !t.choices.is_empty() => {
                            ui.add_space(2.0);
                            ui.label(text("Варианты", 12.5, FAINT));
                            for c in &t.choices {
                                let current = status.choice == Some(c.key);
                                // Неполный вариант можно нажать снова: программа доведёт его до конца.
                                let repair = current && status.state == State::Partial;
                                if choice_row(ui, c.label, current, c.recommended, enabled) && (!current || repair) {
                                    job = Some(Job::Apply(vec![(t.id, Some(c.key))]));
                                }
                            }
                        }
                        Kind::Action if t.choices.len() > 1 => {
                            ui.horizontal_wrapped(|ui| {
                                for c in t.choices.iter().filter(|c| c.available(&self.sys)) {
                                    if theme::button(ui, c.label, enabled).clicked() {
                                        ask = Some(Some(c.key));
                                    }
                                }
                            });
                        }
                        _ => {}
                    }
                    if !v.changes.is_empty() {
                        let ok = v.changes.iter().filter(|c| c.ok).count();
                        let title = text(format!("Параметры реестра: совпадает {ok} из {}", v.changes.len()), 12.5, DIM);
                        egui::CollapsingHeader::new(title).id_salt((t.id, "reg")).show(ui, |ui| {
                            egui::Grid::new((t.id, "grid")).num_columns(4).spacing(vec2(12.0, 5.0)).show(ui, |ui| {
                                ui.label("");
                                ui.label(text("параметр", 11.5, FAINT));
                                ui.label(text("сейчас", 11.5, FAINT));
                                ui.label(text("вариант", 11.5, FAINT));
                                ui.end_row();
                                for c in &v.changes {
                                    let (g, col) = if c.ok { (icon::CHECK, OK) } else { (icon::DOT, FAINT) };
                                    ui.label(RichText::new(g).font(theme::icons(10.0)).color(col));
                                    ui.add(egui::Label::new(mono(&c.key, 11.5, DIM)).truncate()).on_hover_text(&c.key);
                                    ui.label(mono(&c.current, 11.5, if c.ok { OK } else { TEXT }));
                                    ui.label(mono(&c.target, 11.5, DIM));
                                    ui.end_row();
                                }
                            });
                        });
                    }
                    let can = v.can_revert && (v.saved.is_some() || t.is_tweak() && !matches!(status.state, State::Default | State::Unavailable));
                    if can || v.saved.is_some() {
                        ui.horizontal(|ui| {
                            if can {
                                let hint = if v.saved.is_some() { "Вернёт значения, которые были до первого изменения" } else { "Исходные значения не сохранялись: вернёт значения Windows" };
                                if theme::icon_button(ui, icon::UNDO, "Вернуть как было", enabled).on_hover_text(hint).clicked() {
                                    job = Some(Job::Revert(vec![t.id]));
                                }
                            }
                            if let Some(s) = &v.saved {
                                ui.label(text(format!("изменено {}", when(Some(&s.at))), 12.0, FAINT));
                            }
                        });
                    }
                });
            }
        });
        if self.scroll_to == Some(t.id) {
            self.scroll_to = None;
        }
        if toggle_open && job.is_none() && nav.is_none() && ask.is_none() {
            self.open = if open { None } else { Some(t.id) };
        }
        if let Some(c) = ask {
            self.ask_or_apply(t, c);
        }
        if let Some(p) = nav {
            self.go(p);
        }
        if let Some(j) = job {
            self.start(j);
        }
    }
}

/// Значок и цвет состояния карточки.
pub(super) fn status_look(s: State) -> (Option<&'static str>, Color32) {
    match s {
        State::Applied => (Some(icon::CHECK), OK),
        State::Partial => (Some(icon::WARNING), WARN),
        State::Default => (None, DIM),
        State::Unavailable => (Some(icon::LOCK), FAINT),
        State::Info => (Some(icon::INFO), INFO),
    }
}

fn status_color(s: State) -> Color32 {
    status_look(s).1
}

fn status_pill(ui: &mut Ui, s: &catalog::Status) {
    let (g, c) = status_look(s.state);
    pill(ui, g, &s.text, c);
}

/// Строка варианта: круглая отметка, название и метки «сейчас», «при включении».
fn choice_row(ui: &mut Ui, label: &str, current: bool, recommended: bool, enabled: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    if current {
        p.rect_filled(rect, 9.0, tint(OK, 0.08));
    } else if r.hovered() && enabled {
        p.rect_filled(rect, 9.0, RAISED);
    }
    let c = pos2(rect.left() + 16.0, rect.center().y);
    p.circle_stroke(c, 7.0, Stroke::new(1.5, if current { OK } else { FAINT }));
    if current {
        p.circle_filled(c, 3.5, OK);
    }
    let galley = p.layout_no_wrap(label.into(), FontId::proportional(13.5), if enabled || current { TEXT } else { FAINT });
    let gw = galley.size().x;
    p.galley(pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    let mut x = rect.left() + 32.0 + gw + 10.0;
    for (on, l, col) in [(current, "сейчас", OK), (recommended, "при включении", ACCENT)] {
        if on {
            let g = p.layout_no_wrap(l.into(), FontId::proportional(11.5), col);
            let w = g.size().x + 14.0;
            let chip = Rect::from_min_size(pos2(x, rect.center().y - 10.0), vec2(w, 20.0));
            p.rect_filled(chip, 10.0, tint(col, 0.14));
            p.galley(pos2(chip.left() + 7.0, chip.center().y - g.size().y / 2.0), g, col);
            x += w + 6.0;
        }
    }
    let clicked = enabled && r.clicked();
    if enabled {
        r.on_hover_cursor(CursorIcon::PointingHand);
    }
    clicked
}
