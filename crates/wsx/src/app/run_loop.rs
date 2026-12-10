use super::*;

enum Input {
    Handled,
    Idle,
    Quit,
}

impl App {
    pub fn run(&mut self, terminal: &mut Tui, session: &tui::TerminalSession) -> Result<()> {
        // Kick off async git_info for all worktrees; render immediately with cached data.
        // Results arrive via drain_async_results() in the main loop without blocking.
        self.spawn_git_local_for_all();
        loop {
            if let Some(failure) = session.take_worker_failure() {
                self.set_error(failure);
            }
            if self.suspend_detector.resumed() {
                self.begin_resume_boundary();
                // The outer terminal can lose mouse capture across a sleep.
                self.reassert_terminal_modes = true;
            }
            // Drain async results every iteration so they're never blocked by UI events.
            self.drain_async_results();
            self.open_pending_shell(terminal)?;
            self.reconnect_terminal_after_resume(terminal);
            self.follow_installed_wsx(terminal)?;
            if let Err(error) = self.resume_followed_terminal(terminal) {
                self.set_error(format!("Terminal resume failed: {error}"));
            }

            // ^ docs/ui-state-ownership.md: resume, focus and resize write the modes again;
            // an idle window asks the terminal, because a reset sends no event.
            // ^ A drag sends many resize events: read them all, send one size, draw once.
            let resize_queued = !self.flush_terminal_resize(terminal);
            let mode_check = if resize_queued {
                tui::ModeCheck::Skip
            } else if std::mem::take(&mut self.reassert_terminal_modes) {
                tui::ModeCheck::Reassert
            } else if self.refresh.probe_due() && session.answers() {
                tui::ModeCheck::Probe
            } else {
                tui::ModeCheck::Skip
            };
            if !resize_queued && (self.needs_redraw || mode_check != tui::ModeCheck::Skip) {
                self.ensure_flat();
                let clear_terminal = self.force_terminal_redraw;
                let clear_preview = self.force_preview_redraw;
                self.force_terminal_redraw = false;
                self.force_preview_redraw = false;
                let preview_is_session = self.shows_preview()
                    && matches!(
                        self.current_selection(),
                        Selection::Session(..) | Selection::Pane(..)
                    );
                let cursor = self.terminal_cursor();
                match tui::draw_sync(
                    terminal,
                    session,
                    mode_check,
                    clear_terminal,
                    clear_preview,
                    cursor,
                    |frame, clear_preview| {
                        ui::render(frame, self);
                        if clear_preview {
                            frame.render_widget(Clear, self.preview_area);
                        }
                    },
                ) {
                    Ok(()) => {
                        self.last_rendered_preview_was_session = preview_is_session;
                        self.write_hyperlinks(terminal);
                    }
                    Err(e) => self.set_error(format!("Render failed: {e}")),
                }
                self.needs_redraw = false;
            }

            // ^ Every input already queued is handled before the next frame: a held key
            // draws once per batch, not once per key (docs/design/tui-refresh).
            let mut timeout = self.refresh.wait(
                matches!(self.mode, Mode::Terminal { .. }) || self.pending_terminal_entry.is_some(),
            );
            for _ in 0..self.refresh.input_batch() {
                match self.handle_input(terminal, timeout)? {
                    Input::Quit => return Ok(()),
                    Input::Idle => break,
                    Input::Handled if self.upgrade.is_some() => break,
                    Input::Handled => timeout = Duration::ZERO,
                }
            }
            // ^ A pending upgrade shows its own screen; nothing else runs meanwhile.
            if self.upgrade.is_some() {
                continue;
            }
            if self.should_quit {
                break;
            }
            if let Err(e) = self.tick() {
                self.set_error(format!("Background update failed: {e}"));
            }
        }
        Ok(())
    }

    /// Wait up to `timeout` for one input and handle it.
    fn handle_input(&mut self, terminal: &mut Tui, timeout: Duration) -> Result<Input> {
        let event_mode = match &self.mode {
            _ if self.upgrade.is_some() => EventMode::Normal,
            Mode::Workspace => EventMode::Workspace,
            Mode::Terminal { .. } => EventMode::Terminal,
            Mode::Input { .. }
            | Mode::Search { .. }
            | Mode::GroupManager { .. }
            | Mode::GlobalSettings { .. }
            | Mode::IntegrationManager { .. }
            | Mode::RoutinePresetPicker { .. }
            | Mode::RoutineEditor { .. } => EventMode::Input,
            // ^ The chat and the New chat form take every character themselves.
            // ^ The sidebar takes the keys of Home's list, as Home does.
            Mode::Chats { home }
                if home.new_chat.is_some()
                    || home.line.is_some()
                    // ^ Its capitals A and D are characters.
                    || home.closing().is_some_and(|(_, unapplied)| unapplied > 0)
                    || (!home.overlay()
                        && home.view.as_ref().is_some_and(|view| {
                            view.focus() != crate::chat_view::Region::Rail
                        })) =>
            {
                EventMode::Input
            }
            _ => EventMode::Normal,
        };
        let terminal_prefix_was_pending =
            event_mode == EventMode::Terminal && self.terminal_escape_chord.is_pending();
        let terminal_sidebar_before =
            (event_mode == EventMode::Terminal).then(|| self.effective_terminal_sidebar());
        let action = poll_event(timeout, event_mode, &mut self.terminal_escape_chord)?;
        let action = action.map(|action| {
            self.refresh.input();
            if matches!(action, Action::Resize | Action::FocusGained) {
                self.reassert_terminal_modes = true;
                self.needs_redraw = true;
            }
            if action == Action::FocusGained {
                Action::None
            } else {
                action
            }
        });
        let handled = if action.is_some() {
            Input::Handled
        } else {
            Input::Idle
        };
        let mut terminal_sidebar_action = false;
        if self.upgrade.is_some() {
            match action {
                Some(Action::Quit) => return Ok(Input::Quit),
                Some(Action::Select) => self.open_on_running_daemon(),
                Some(Action::None) | None => {}
                // A resize or any other key repaints the same screen.
                Some(_) => self.needs_redraw = true,
            }
            self.retry_upgrade();
            return Ok(handled);
        }
        if let Some(action) = action {
            if action == Action::Quit && matches!(self.mode, Mode::Workspace) {
                return Ok(Input::Quit);
            }
            if action != Action::None && action_needs_immediate_redraw(&action) {
                self.needs_redraw = true;
            }
            terminal_sidebar_action = action == Action::ToggleTerminalSidebar;
            if let Err(e) = self.dispatch(action, terminal) {
                if e.is::<tui::TerminalModeError>() {
                    return Err(e);
                }
                self.set_error(format!("Action failed: {e}"));
            }
        }
        if terminal_prefix_was_pending
            != (matches!(self.mode, Mode::Terminal { .. })
                && self.terminal_escape_chord.is_pending())
        {
            self.needs_redraw = true;
        }
        if !terminal_sidebar_action {
            self.sync_terminal_sidebar_geometry(terminal_sidebar_before);
        }
        Ok(if self.should_quit {
            Input::Quit
        } else {
            handled
        })
    }

    /// After a frame of chat mode: the web links in view are written again inside the terminal's
    /// hyperlink escape, where the terminal reads it (`hyperlink`).
    fn write_hyperlinks(&self, terminal: &mut Tui) {
        let Mode::Chats { home } = &self.mode else {
            return;
        };
        let runs = home.areas.urls.borrow();
        if runs.is_empty() || !crate::hyperlink::supported(|name| std::env::var(name).ok()) {
            return;
        }
        let out = terminal.backend_mut();
        // ^ A failed write is a terminal that went away: the loop finds it at its next draw.
        let _ = crossterm::execute!(out, crossterm::terminal::BeginSynchronizedUpdate);
        let _ = crate::hyperlink::emit(out, &runs);
        let _ = crossterm::execute!(out, crossterm::terminal::EndSynchronizedUpdate);
    }

    pub(super) fn drain_terminal_stream(&mut self) {
        let mut messages = Vec::new();
        if let Some(active) = self.terminal_stream.as_ref() {
            loop {
                match active.stream.try_recv() {
                    Ok(message) => messages.push((active.generation, active.epoch, message)),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        messages.push((
                            active.generation,
                            active.epoch,
                            runtime::TerminalServerMessage::Error(runtime::ApiError::new(
                                "stream_disconnected",
                                "terminal update stream disconnected",
                            )),
                        ));
                        break;
                    }
                }
            }
        }
        for (generation, epoch, message) in messages {
            if self
                .terminal_stream
                .as_ref()
                .is_none_or(|active| active.generation != generation)
            {
                continue;
            }
            match message {
                runtime::TerminalServerMessage::Update(update) => {
                    self.apply_terminal_update(generation, epoch, update)
                }
                runtime::TerminalServerMessage::ClipboardWrite(text) => {
                    if let Err(error) = crate::tui::copy_to_clipboard(&text) {
                        self.set_error(format!("Clipboard write failed: {error}"));
                    }
                }
                // ^ docs/daemon-live-upgrade.md: a replaced daemon keeps the PTY, so
                // reattach snapshot-first instead of leaving the terminal.
                runtime::TerminalServerMessage::Error(error)
                    if self.stream_loss_reattaches(&error) =>
                {
                    self.clear_active_terminal_selection();
                    self.begin_resume_boundary();
                    break;
                }
                runtime::TerminalServerMessage::Error(error) => {
                    self.clear_active_terminal_selection();
                    self.terminal_stream = None;
                    self.pending_terminal_entry = None;
                    self.mode = Mode::Workspace;
                    let (level, message) = terminal_stream_failure_notice(&error);
                    match level {
                        NoticeLevel::Warning => self.set_warning(message),
                        NoticeLevel::Error => self.set_error(message),
                        NoticeLevel::Info | NoticeLevel::Success => self.set_status(message),
                    }
                    break;
                }
                // ^ Only proof that wsxd still sends; the reader's idle limit is the use.
                runtime::TerminalServerMessage::Heartbeat => {}
                runtime::TerminalServerMessage::Exited => {
                    let pane_id = self.terminal_stream.as_ref().map(|active| active.pane_id);
                    self.terminal_program_exited(pane_id);
                    break;
                }
            }
        }
    }

    /// The one end of a pane's program, from the stream's `Exited` or from a snapshot that
    /// first reports `exited` (a reattach, or no stream). Enter on the pane must already start
    /// it again, and the chat's `S` makes a new shell.
    pub(super) fn terminal_program_exited(&mut self, pane_id: Option<runtime::PaneId>) {
        self.clear_active_terminal_selection();
        self.terminal_stream = None;
        self.pending_terminal_entry = None;
        self.pending_terminal_resume = None;
        if let Some(pane_id) = pane_id {
            self.terminal_surfaces.forget(pane_id);
            if let Some(pane) = self.pane_mut(pane_id) {
                pane.exited = true;
            }
        }
        self.mode = self.mode_after_terminal(pane_id);
        self.set_warning("Terminal process exited\nEnter starts it again; d closes the session");
    }

    pub(super) fn apply_terminal_update(
        &mut self,
        generation: u64,
        epoch: u64,
        update: runtime::TerminalUpdate,
    ) {
        let (pane_id, terminal_id) = update.identity();
        let stream_identity = self.terminal_stream.as_ref().map(|active| {
            (
                active.generation,
                active.epoch,
                active.pane_id,
                active.terminal_id,
            )
        });
        if stream_identity != Some((generation, epoch, pane_id, terminal_id)) {
            return;
        }
        let pending_frame = match self.pending_terminal_entry {
            Some(pending) => match &update {
                runtime::TerminalUpdate::Full(frame)
                    if pending.matches_frame(generation, frame) =>
                {
                    Some((
                        pending,
                        self.terminal_surfaces.frame(pane_id, terminal_id) == Some(frame),
                    ))
                }
                _ => {
                    self.request_terminal_resync(generation);
                    return;
                }
            },
            None => None,
        };
        let new_epoch = self.terminal_surfaces.epoch() != Some(epoch);
        if new_epoch || !self.terminal_surfaces.contains(epoch, pane_id, terminal_id) {
            self.terminal_surfaces
                .activate_stream(epoch, pane_id, terminal_id);
        }
        match self.terminal_surfaces.apply(epoch, update) {
            SurfaceUpdate::Applied => {
                if let Some((pending, _)) = pending_frame {
                    self.activate_pending_terminal_entry(pending);
                }
                // Streamed terminal frames are complete projections. Let Ratatui diff one draw;
                // transition-only stale-glyph cleanup remains owned by update_scroll.
                self.needs_redraw = true;
            }
            SurfaceUpdate::Resync => self.request_terminal_resync(generation),
            SurfaceUpdate::Ignored => match pending_frame {
                Some((pending, true)) => {
                    self.activate_pending_terminal_entry(pending);
                    self.needs_redraw = true;
                }
                Some(_) => self.request_terminal_resync(generation),
                None => {}
            },
        }
    }

    pub(super) fn request_terminal_resync(&self, generation: u64) {
        if let Some(active) = self
            .terminal_stream
            .as_ref()
            .filter(|active| active.generation == generation)
        {
            active.stream.request_resync();
        }
    }

    pub(super) fn pending_terminal_entry_is_current(&self, pending: PendingTerminalEntry) -> bool {
        let mode_matches = matches!(self.mode, Mode::Workspace)
            || matches!(self.mode, Mode::Terminal { pane_id } if pane_id == pending.pane_id);
        mode_matches
            && self.selected_terminal_identity() == Some((pending.pane_id, pending.terminal_id))
    }

    pub(super) fn activate_pending_terminal_entry(&mut self, pending: PendingTerminalEntry) {
        if self.pending_terminal_entry != Some(pending) {
            return;
        }
        if !self.pending_terminal_entry_is_current(pending) {
            self.pending_terminal_entry = None;
            self.terminal_stream = None;
            return;
        }
        self.pending_terminal_entry = None;
        self.mode = Mode::Terminal {
            pane_id: pending.pane_id,
        };
    }

    pub(super) fn cancel_pending_terminal_entry_if_stale(&mut self) {
        let stale = self
            .pending_terminal_entry
            .is_some_and(|pending| !self.pending_terminal_entry_is_current(pending));
        if stale {
            self.pending_terminal_entry = None;
            self.terminal_stream = None;
        }
    }

    pub(super) fn drain_async_results(&mut self) {
        self.drain_terminal_stream();
        // Background repo discovery — survives modal opens. We dedup on the
        // spot so the list stays clean even across re-scans.
        if let Some(rx) = self.repo_scan_rx.as_ref() {
            loop {
                match rx.try_recv() {
                    Ok(path) => {
                        if !self.scanned_repos.iter().any(|p| p == &path) {
                            self.scanned_repos.push(path);
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.repo_scan_rx = None;
                        break;
                    }
                }
            }
        }
        while let Ok((path, outcome)) = self.fetch_rx.try_recv() {
            self.apply_fetch_result(path, outcome);
        }
        while let Ok((path, info)) = self.git_local_rx.try_recv() {
            self.apply_git_local_result(path, info);
        }
        while let Ok(result) = self.bg_rx.try_recv() {
            self.apply_bg_result(result);
        }
        loop {
            let signal = self.runtime_event_rx.try_recv();
            match signal {
                Ok(signal) => self.apply_runtime_event(signal),
                Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected) => break,
            }
        }
        while let Ok(result) = self.runtime_rx.try_recv() {
            match result {
                RuntimeResult::FullRefresh(result) => self.apply_runtime_refresh(result),
                RuntimeResult::SessionRefresh(result) => self.apply_runtime_session_refresh(result),
                RuntimeResult::ResumeRefresh { generation, result } => {
                    self.apply_resume_refresh(generation, result)
                }
                RuntimeResult::Frame(frame) => self.apply_runtime_frame(frame),
                RuntimeResult::UpgradeAttempt(result) => self.apply_upgrade_attempt(result),
                RuntimeResult::FollowCheck(target) => {
                    self.follow_check_pending = false;
                    self.follow_target = target;
                }
                RuntimeResult::PluginView {
                    generation,
                    plugin_id,
                    pane_id,
                    result,
                } => self.apply_plugin_view(generation, &plugin_id, pane_id, result),
            }
        }
        self.apply_chat_asks();
        while let Ok(result) = self.routine_rx.try_recv() {
            self.apply_routine_result(result);
        }
        if let Ok(v) = self.update_rx.try_recv() {
            self.update_available = Some(v);
            self.needs_redraw = true;
        }
        if let Ok(result) = self.integration_scan_rx.try_recv() {
            self.apply_integration_scan(result);
        }
    }

    // An unannounced disconnect, or a lease that ran out while wsxd was busy, reattaches once
    // without a takeover; a repeat within the window is a failure. Only a takeover
    // (`lease_transferred`) moves the pane (docs/web-client-terminal.md "Reconnect").
    pub(super) fn stream_loss_reattaches(&mut self, error: &runtime::ApiError) -> bool {
        match error.code.as_str() {
            "daemon_handoff" => true,
            "stream_disconnected" | "lease_lost" => {
                let now = Instant::now();
                let repeated = self
                    .last_stream_reattach
                    .is_some_and(|last| now.duration_since(last) < STREAM_REATTACH_WINDOW);
                self.last_stream_reattach = Some(now);
                !repeated
            }
            _ => false,
        }
    }

    pub(super) fn prepare_terminal_resume(&mut self) -> Option<u64> {
        if self.pending_terminal_entry.take().is_some() {
            self.terminal_stream = None;
            return None;
        }
        let active_identity = self
            .terminal_stream
            .take()
            .map(|active| (active.pane_id, active.terminal_id))
            .or_else(|| {
                self.pending_terminal_resume
                    .take()
                    .map(|pending| (pending.pane_id, pending.terminal_id))
            })?;
        self.terminal_surfaces.reset();
        self.terminal_stream_generation = self.terminal_stream_generation.wrapping_add(1);
        let generation = self.terminal_stream_generation;
        self.pending_terminal_resume = Some(PendingTerminalResume {
            pane_id: active_identity.0,
            terminal_id: active_identity.1,
            generation,
            snapshot_ready: false,
            connecting: false,
        });
        Some(generation)
    }

    pub(super) fn begin_resume_boundary(&mut self) {
        self.refresh.restart(crate::refresh::Read::Selection);
        self.refresh.restart(crate::refresh::Read::Workspace);
        let Some(generation) = self.prepare_terminal_resume() else {
            self.terminal_surfaces.reset();
            self.spawn_runtime_session_refresh();
            self.needs_redraw = true;
            return;
        };
        let tx = self.runtime_tx.clone();
        let client = self.runtime_client.clone();
        std::thread::spawn(move || {
            let result = (|| {
                runtime::ensure_background_available(&client)?;
                ops::runtime_snapshot(&client)
            })();
            let _ = tx.send(RuntimeResult::ResumeRefresh { generation, result });
        });
        self.needs_redraw = true;
    }

    pub(super) fn apply_resume_refresh(
        &mut self,
        generation: u64,
        result: Result<runtime::Snapshot>,
    ) {
        let Some(target) = self
            .pending_terminal_resume
            .as_ref()
            .filter(|target| target.generation == generation)
        else {
            return;
        };
        let (pane_id, terminal_id) = (target.pane_id, target.terminal_id);
        let snapshot = match result {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.pending_terminal_resume = None;
                self.mode = Mode::Workspace;
                self.apply_runtime_event(runtime::EventSignal::Disconnected(error.to_string()));
                return;
            }
        };
        let target = snapshot
            .panes
            .iter()
            .find(|pane| pane.id == pane_id && pane.terminal_id == terminal_id)
            .map(|pane| pane.exited);
        self.apply_projected_snapshot(snapshot, None);
        match target {
            Some(false) => {
                if let Some(target) = self.pending_terminal_resume.as_mut() {
                    target.snapshot_ready = true;
                }
            }
            Some(true) => self.terminal_program_exited(Some(pane_id)),
            None => {
                self.pending_terminal_resume = None;
                self.mode = self.mode_after_terminal(Some(pane_id));
                self.set_warning("Terminal closed while wsx was reconnecting");
            }
        }
    }

    pub(super) fn reconnect_terminal_after_resume(&mut self, terminal: &Tui) {
        let Some(target) = self
            .pending_terminal_resume
            .as_mut()
            .filter(|target| target.snapshot_ready && !target.connecting)
        else {
            return;
        };
        target.connecting = true;
        let (pane_id, terminal_id, generation) =
            (target.pane_id, target.terminal_id, target.generation);
        let size = self.terminal_pane_size(terminal);
        self.spawn_terminal_connect(
            "reconnect terminal".into(),
            ConnectRequest {
                kind: ConnectKind::Resume,
                generation,
                pane_id,
                terminal_id,
                controller_id: self.terminal_controller_id,
                size,
                target: String::new(),
                focus_session: None,
                restart: false,
            },
        );
    }
}
