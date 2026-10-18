use super::*;
use crate::board_session_producer::{Decision, Policy, View};
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn camera_publication_during_pan_cannot_leave_update_or_end_dragging() -> TestResult {
    for event in [
        ViewportInputEvent::PointerMove {
            x: 80.0,
            y: 20.0,
            dt_ms: 16.0,
        },
        ViewportInputEvent::PointerUp,
    ] {
        let (mut store, mut window) = camera_ack_tests::fixture(0)?;
        let saved = window.context;
        let installation = Uuid::new_v4();
        window.set_session_activation(installation);
        let mut controller = ViewportController::default();
        controller.camera.resize(glam::Vec2::splat(800.0), 1.0);
        window.observe_session_camera(controller.camera);
        controller.apply_all([
            ViewportInputEvent::PointerDown { x: 0.0, y: 0.0 },
            ViewportInputEvent::PointerMove {
                x: 40.0,
                y: 10.0,
                dt_ms: 16.0,
            },
        ]);
        window.observe_session_camera(controller.camera);
        assert!(controller.is_dragging());
        let before = controller.camera;
        let receipt = camera_ack_tests::save(&mut store, saved)?;
        assert!(window.acknowledge_camera_revision(saved, receipt.current_revision, receipt.camera_revision));
        assert!(apply_board_pan_input(&mut controller, Some(window.context), saved, event).is_err());
        assert!(!controller.is_dragging() && !controller.is_animating());
        assert_eq!(controller.camera, before);
        let tracking = window.session_tracking.as_ref().ok_or("tracking")?;
        let view = View {
            context: window.context,
            installation,
            stamp: Some(tracking.capture()?),
            dirty: tracking.dirty(),
            moving: controller.is_dragging() || controller.is_animating(),
            stream_input: None,
        };
        assert_eq!(
            Policy::new(Duration::from_millis(100))
                .ok_or("policy")?
                .decide(view, tokio::time::Instant::now()),
            Decision::Ready
        );
    }
    Ok(())
}

#[test]
fn compatible_pan_input_preserves_drag_and_pointer_up_inertia() -> TestResult {
    let (_, window) = camera_ack_tests::fixture(0)?;
    let mut controller = ViewportController::default();
    controller.camera.resize(glam::Vec2::splat(800.0), 1.0);
    controller.apply(ViewportInputEvent::PointerDown { x: 0.0, y: 0.0 });
    apply_board_pan_input(
        &mut controller,
        Some(window.context),
        window.context,
        ViewportInputEvent::PointerMove {
            x: 40.0,
            y: 10.0,
            dt_ms: 16.0,
        },
    )?;
    assert!(controller.is_dragging());
    apply_board_pan_input(
        &mut controller,
        Some(window.context),
        window.context,
        ViewportInputEvent::PointerUp,
    )?;
    assert!(!controller.is_dragging() && controller.is_animating());
    Ok(())
}

#[test]
fn abandoned_animation_tick_keeps_partial_camera_change_dirty_and_stops_motion() -> TestResult {
    let (_, mut window) = camera_ack_tests::fixture(0)?;
    window.set_session_activation(Uuid::new_v4());
    let mut controller = ViewportController::default();
    controller.camera.resize(glam::Vec2::splat(800.0), 1.0);
    window.observe_session_camera(controller.camera);
    let captured = window.session_tracking.as_ref().ok_or("tracking")?.capture()?;
    window.acknowledge_session_capture(captured, controller.camera)?;
    controller.apply_all([
        ViewportInputEvent::PointerDown { x: 0.0, y: 0.0 },
        ViewportInputEvent::PointerMove {
            x: 40.0,
            y: 10.0,
            dt_ms: 16.0,
        },
        ViewportInputEvent::PointerUp,
        ViewportInputEvent::Tick { dt_ms: 8.0 },
    ]);
    assert!(controller.is_animating());
    assert!(finish_camera_tick(&mut controller, Ok(())).is_ok());
    assert!(controller.is_animating());
    let advanced = controller.camera;
    assert_eq!(
        finish_camera_tick::<()>(&mut controller, Err("presentation unavailable".into())),
        Err("presentation unavailable".into())
    );
    window.observe_session_camera(controller.camera);
    assert_eq!(controller.camera, advanced);
    assert!(!controller.is_animating() && !controller.is_dragging());
    assert!(window.session_tracking.as_ref().ok_or("tracking")?.dirty());
    Ok(())
}

#[test]
fn failed_fit_tick_cancels_the_transition_at_its_displayed_camera() -> TestResult {
    let (_, mut window) = camera_ack_tests::fixture(0)?;
    window.set_session_activation(Uuid::new_v4());
    let mut controller = ViewportController::default();
    controller.camera.resize(glam::Vec2::splat(800.0), 1.0);
    window.observe_session_camera(controller.camera);
    let captured = window.session_tracking.as_ref().ok_or("tracking")?.capture()?;
    window.acknowledge_session_capture(captured, controller.camera)?;
    controller.animate_spatial_fit(
        WorldRect {
            min_x: 100.0,
            min_y: 200.0,
            max_x: 4100.0,
            max_y: 3200.0,
        },
        24.0,
        0.28,
    );
    controller.apply(ViewportInputEvent::Tick { dt_ms: 8.0 });
    let progress = controller.transition_progress().ok_or("transition")?;
    assert!(progress > 0.0 && progress < 1.0);
    let displayed = controller.camera;
    assert!(finish_camera_tick::<()>(&mut controller, Err("presentation unavailable".into())).is_err());
    window.observe_session_camera(controller.camera);
    assert_eq!(controller.camera, displayed);
    assert!(controller.transition_progress().is_none());
    assert!(!controller.is_animating() && !controller.is_dragging());
    assert!(window.session_tracking.as_ref().ok_or("tracking")?.dirty());
    Ok(())
}
