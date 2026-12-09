use super::*;

impl App {
    pub(super) fn wake(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        let App::Running(shell) = self else {
            if let Wake::Call(host::Call::Evaluate(_, reply)) = wake {
                reply(None);
            }
            return;
        };
        match wake {
            Wake::Servo => shell.servo.spin_event_loop(),
            Wake::Push => shell.push_valve(),
            Wake::Park(hide_gen, playing) => shell.park(hide_gen, playing),
            Wake::Call(call) => shell.obey(call, event_loop),
            Wake::Quit => shell.quit(event_loop),
            Wake::Answer(id, answer) => shell.answer(id, answer),
        }
    }

    pub(super) fn window_changed(
        &mut self,
        _event_loop: &ActiveEventLoop,
        id: WindowId,
        event: WindowEvent,
    ) {
        let App::Running(shell) = self else {
            return;
        };
        shell.servo.spin_event_loop();
        let Some(window) = shell.window().filter(|window| window.id() == id) else {
            return;
        };
        let Some(webview) = shell.webview() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => {
                shell.hide_window();
                shell.link.send(FromWindow::Close);
            }
            WindowEvent::RedrawRequested => {
                let now = std::time::Instant::now();
                let coasted = shell.fling.borrow_mut().tick(now);
                if let Some((x, y)) = coasted {
                    let (left, top) = shell.fling.borrow().point();
                    webview.notify_scroll_event(
                        Scroll::Delta(WebViewVector::Device(DeviceVector2D::new(
                            x as f32, y as f32,
                        ))),
                        WebViewPoint::Device(DevicePoint::new(left as f32, top as f32)),
                    );
                }
                let moved = shell.glide.borrow_mut().tick(now);
                if moved.is_none() && coasted.is_some() {
                    shell.servo.spin_event_loop();
                }
                if let Some((x, y)) = moved {
                    let (left, top) = shell.glide.borrow().point();
                    webview.notify_scroll_event(
                        Scroll::Delta(WebViewVector::Device(DeviceVector2D::new(
                            x as f32, y as f32,
                        ))),
                        WebViewPoint::Device(DevicePoint::new(left as f32, top as f32)),
                    );
                    shell.servo.spin_event_loop();
                }
                webview.paint();
                shell.context.present();
                shell.painted.set(true);
                if shell.glide.borrow().active() || shell.fling.borrow().active() {
                    window.request_redraw();
                }
            }
            WindowEvent::Resized(size) => {
                webview.resize(size);
                shell.note_size(&window);
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                webview.set_hidpi_scale_factor(Scale::new(scale_factor as f32));
            }
            WindowEvent::Focused(focused) => {
                webview.set_focused(focused);
                if focused {
                    shell.shown();
                } else if let Some(clipboard) = shell.clipboard.as_ref() {
                    clipboard.poke();
                }
            }
            WindowEvent::Occluded(hidden) => {
                if hidden {
                    if shell.hidden_since.get().is_none() {
                        shell.hidden_since.set(Some(Instant::now()));
                        shell.hide_gen.set(shell.hide_gen.get().wrapping_add(1));
                    }
                } else {
                    shell.shown();
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => shell.held.set(modifiers.state()),
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed && shell.shortcut(&event.logical_key) {
                    return;
                }
                shell.send(InputEvent::Keyboard(keys::event(&event, shell.held.get())));
            }
            WindowEvent::Ime(Ime::Preedit(text, _)) => {
                if text.is_empty() {
                    return;
                }
                if !shell.composing.replace(true) {
                    shell.compose(CompositionState::Start, String::new());
                }
                shell.compose(CompositionState::Update, text);
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                if !shell.composing.replace(false) {
                    shell.compose(CompositionState::Start, String::new());
                }
                shell.compose(CompositionState::End, text);
            }
            WindowEvent::CursorMoved { position, .. } => {
                shell.pointer.set(position);
                shell.send(InputEvent::MouseMove(MouseMoveEvent::new(shell.point())));
            }
            WindowEvent::CursorLeft { .. } => {
                shell.over_slider.set(false);
                shell.send(InputEvent::MouseLeftViewport(
                    MouseLeftViewportEvent::default(),
                ));
            }
            WindowEvent::MouseInput {
                state,
                button: pressed,
                ..
            } => {
                let down = state == ElementState::Pressed;
                if down {
                    shell.fling.borrow_mut().stop();
                    shell.glide.borrow_mut().stop();
                }
                match pressed {
                    WinitButton::Back if down && webview.can_go_back() => {
                        webview.go_back(1);
                    }
                    WinitButton::Forward if down && webview.can_go_forward() => {
                        webview.go_forward(1);
                    }
                    WinitButton::Back | WinitButton::Forward => {}
                    other => shell.send(InputEvent::MouseButton(MouseButtonEvent::new(
                        if down {
                            MouseButtonAction::Down
                        } else {
                            MouseButtonAction::Up
                        },
                        button(other),
                        shell.point(),
                    ))),
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let (x, y) = wheel(delta, window.scale_factor());
                if shell.debug {
                    eprintln!("wheel {delta:?} {phase:?}");
                }
                if shell.smooth.get()
                    && !shell.over_slider.get()
                    && matches!(delta, MouseScrollDelta::PixelDelta(..))
                    && !shell.held.get().control_key()
                {
                    shell.glide.borrow_mut().stop();
                    let now = std::time::Instant::now();
                    let at = shell.pointer.get();
                    let mut fling = shell.fling.borrow_mut();
                    if phase == TouchPhase::Started {
                        fling.stop();
                    }
                    if x != 0.0 || y != 0.0 {
                        fling.touch(-x, -y, (at.x, at.y), now);
                        webview.notify_scroll_event(
                            Scroll::Delta(WebViewVector::Device(DeviceVector2D::new(
                                -x as f32, -y as f32,
                            ))),
                            WebViewPoint::Device(DevicePoint::new(at.x as f32, at.y as f32)),
                        );
                    }
                    if phase == TouchPhase::Ended {
                        fling.release(now);
                    }
                    drop(fling);
                    window.request_redraw();
                    return;
                }
                if shell.smooth.get()
                    && !shell.over_slider.get()
                    && matches!(delta, MouseScrollDelta::LineDelta(..))
                    && !shell.held.get().control_key()
                {
                    let at = shell.pointer.get();
                    shell.glide.borrow_mut().add(
                        -x,
                        -y,
                        window.scale_factor(),
                        (at.x, at.y),
                        std::time::Instant::now(),
                    );
                    window.request_redraw();
                    return;
                }
                let mode = WheelMode::DeltaPixel;
                shell.send(InputEvent::Wheel(WheelEvent::new(
                    WheelDelta { x, y, z: 0.0, mode },
                    shell.point(),
                )));
            }
            _ => {}
        }
    }
}
