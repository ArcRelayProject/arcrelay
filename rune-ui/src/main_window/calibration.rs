//! Calibration belongs to the controller window. Overlay windows only show
//! progress and forward cancellation, including on remote displays.
use super::*;
use std::time::{Duration, Instant};

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Starting,
    Checking,
    Beginning,
    Sampling,
    Transition,
    Finishing,
}
#[derive(Default)]
pub(super) struct Calibration {
    pub(super) targets: Vec<Value>,
    pub(super) index: usize,
    pub(super) session: String,
    display: Option<String>,
    camera: String,
    phase: Phase,
    observations: std::collections::VecDeque<[f64; 3]>,
    stable: Option<Instant>,
    fresh: Option<Instant>,
    transition: Option<Instant>,
    last_frame: Option<u64>,
    captured_frame: Option<u64>,
    samples: u8,
    progress: f64,
    capturing: bool,
    sending: bool,
    last_sent: Option<Instant>,
}

impl Calibration {
    pub(super) fn description(&self, state: &State) -> String {
        let label = match self.phase {
            Phase::Starting | Phase::Checking => "请面向摄像头",
            Phase::Transition => "切换屏幕",
            Phase::Finishing => "正在保存",
            _ => "请注视圆点",
        };
        format!("{}  {:.0}%", state.tr(label), self.progress * 100.)
    }
    fn reset(&mut self) {
        self.observations.clear();
        self.stable = None;
        self.fresh = None;
        self.samples = 0;
        self.progress = 0.;
        self.last_sent = None;
    }
    fn observe(&mut self, status: &Value, now: Instant) {
        let Some(frame) = status["inferredFrames"].as_u64() else {
            return;
        };
        if self.last_frame == Some(frame) {
            return;
        }
        self.last_frame = Some(frame);
        let o = &status["observation"];
        let confidence = status["faceConfidence"].as_f64().unwrap_or_default();
        let pose = ["headYaw", "headPitch", "headRoll"]
            .map(|key| o[key].as_f64().unwrap_or(f64::INFINITY));
        let [yaw, pitch, roll] = pose.map(f64::abs);
        let usable = if self.phase == Phase::Checking {
            confidence >= 0.60 && yaw <= 80. && pitch <= 60. && roll <= 50.
        } else {
            confidence >= 0.68
                && yaw <= 55.
                && pitch <= 40.
                && roll <= 35.
                && flag(o, "leftEyeOpen")
                && flag(o, "rightEyeOpen")
                && o["gazeX"].is_number()
                && o["gazeY"].is_number()
                && o["gazeZ"].as_f64().is_some_and(|z| z.abs() >= 0.1)
        };
        if !usable {
            self.observations.clear();
            self.stable = None;
            return;
        }
        self.fresh = Some(now);
        if self.observations.len() == 6 {
            self.observations.pop_front();
        }
        self.observations.push_back(pose);
    }
    fn steady(&self) -> bool {
        self.observations.len() >= 4
            && [7., 7., 8.].into_iter().enumerate().all(|(i, limit)| {
                let axis = self.observations.iter().map(|p| p[i]);
                axis.clone().fold(f64::NEG_INFINITY, f64::max) - axis.fold(f64::INFINITY, f64::min)
                    <= limit
            })
    }
    fn targets(config: &Value, runtime: &Value, refine: Option<&str>) -> Vec<Value> {
        let mut displays = config["layout"]["displays"]
            .as_object()
            .into_iter()
            .flat_map(|map| map.values())
            .collect::<Vec<_>>();
        let coords =
            |d: &Value, key: &str| ["y", "x"].map(|axis| d[key][axis].as_i64().unwrap_or_default());
        displays.sort_by_key(|d| coords(d, "deskRectUm"));
        let mut targets = Vec::new();
        for d in &displays {
            let id = str_at(d, "displayId");
            if runtime["displayAvailability"][id] == "Offline"
                || refine.is_some_and(|wanted| wanted != id)
            {
                continue;
            }
            // Screen indices are local to one device, not the workspace.
            let screen = displays
                .iter()
                .filter(|other| {
                    other["deviceId"] == d["deviceId"]
                        && coords(other, "logicalBounds") < coords(d, "logicalBounds")
                })
                .count();
            for v in [0.18, 0.5, 0.82] {
                for u in [0.18, 0.5, 0.82] {
                    targets.push(json!({"display":d,"u":u,"v":v,"screen":screen}));
                }
            }
        }
        targets
    }
}

impl State {
    pub(super) fn begin_calibration(&mut self, display: Option<String>) {
        if self.calibration.phase != Phase::Idle {
            return;
        }
        let camera = self.field_text("gaze-camera").to_owned();
        if camera.is_empty() {
            self.feedback(self.tr("请选择相机"), true);
            return;
        }
        let targets = Calibration::targets(
            &self.datum("input")["configuration"],
            self.datum("input"),
            display.as_deref(),
        );
        if targets.is_empty() {
            self.feedback(self.tr("没有可用的显示器"), true);
            return;
        }
        self.calibration = Calibration {
            camera,
            display,
            targets,
            session: uuid::Uuid::new_v4().to_string(),
            phase: Phase::Checking,
            ..Default::default()
        };
        self.host.input_timer(Some(60));
        if matches!(
            str_at(self.datum("gaze"), "state"),
            "" | "idle" | "stopped" | "failed"
        ) {
            self.calibration.phase = Phase::Starting;
            self.calibration_call(
                "start",
                "start_gaze_tracking",
                json!({"cameraId":self.calibration.camera}),
            );
        }
    }
    fn calibration_call(&self, tag: &str, command: &str, args: Value) {
        self.call(
            format!("cal:{}:{tag}", self.calibration.session),
            command,
            args,
        );
    }
    pub(super) fn gaze_status(&mut self, status: Value) {
        if !status.is_object() {
            return;
        }
        self.calibration.observe(&status, Instant::now());
        self.store("gaze", status);
    }
    fn overlay(&self, stage: &str, target: &Value, next: Option<&Value>) {
        let c = &self.calibration;
        let display = &target["display"];
        let event = json!({"sessionId":c.session,"stage":stage,"sourceDeviceId":self.datum("input")["serviceInstanceId"],
            "targetDeviceId":display["deviceId"],"displayId":display["displayId"],"screenIndex":target["screen"],
            "nextScreenIndex":next.map(|n|&n["screen"]),"screenName":display["name"],"nextScreenName":next.map(|n|&n["display"]["name"]),
            "targetU":target["u"],"targetV":target["v"],"dwellProgress":c.progress,"current":c.index,"total":c.targets.len()});
        self.calibration_call(
            if stage == "close" { "close" } else { "flow" },
            "send_gaze_calibration_overlay",
            json!({"event":event}),
        );
    }
    pub(super) fn calibration_tick(&mut self) {
        let now = Instant::now();
        let c = &mut self.calibration;
        if c.phase == Phase::Transition && c.transition.is_some_and(|deadline| now >= deadline) {
            c.reset();
            c.phase = Phase::Sampling;
        }
        if !matches!(c.phase, Phase::Checking | Phase::Sampling) || c.capturing {
            return;
        }
        let fresh = c
            .fresh
            .is_some_and(|t| now.duration_since(t) <= Duration::from_millis(700));
        let elapsed = if fresh && c.steady() {
            now.duration_since(*c.stable.get_or_insert(now))
                .as_secs_f64()
        } else {
            c.stable = None;
            0.
        };
        if c.phase == Phase::Checking {
            c.progress = (elapsed / 0.6).min(1.);
            if c.progress >= 1. {
                c.phase = Phase::Beginning;
                let args = json!({"cameraId":c.camera,"displayId":c.display});
                self.calibration_call("begin", "begin_gaze_calibration", args);
            }
            return;
        }
        let target = c.targets[c.index].clone();
        c.progress = if elapsed > 0. {
            (elapsed / 0.32).min(1.) * 0.35 + f64::from(c.samples) * 0.13
        } else {
            0.
        };
        if c.sending {
            return;
        }
        if elapsed >= 0.32 && c.captured_frame != c.last_frame {
            c.capturing = true;
            c.captured_frame = c.last_frame;
            let rect = &target["display"]["deskRectUm"];
            let coord = |axis: &str, span: &str, p: &str| {
                (rect[axis].as_f64().unwrap_or_default()
                    + rect[span].as_f64().unwrap_or_default() * target[p].as_f64().unwrap_or(0.5))
                .round() as i64
            };
            self.calibration_call(
                "sample",
                "capture_gaze_calibration_sample",
                json!({"deskXUm":coord("x","width","u"),"deskYUm":coord("y","height","v")}),
            );
        } else if c
            .last_sent
            .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(80))
        {
            c.sending = true;
            c.last_sent = Some(now);
            self.overlay(if fresh { "calibrating" } else { "paused" }, &target, None);
        }
    }
    pub(super) fn calibration_reply(&mut self, tag: &str, result: Result<Value, String>) {
        let Some((session, action)) = tag[4..].split_once(':') else {
            return;
        };
        if session != self.calibration.session || action == "close" {
            return;
        }
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                self.feedback(error, true);
                if action == "sample" {
                    self.calibration.capturing = false;
                    self.calibration.stable = None;
                } else {
                    self.cancel_calibration();
                }
                return;
            }
        };
        let c = &mut self.calibration;
        match action {
            "start" | "begin" => {
                c.reset();
                c.phase = if action == "start" {
                    Phase::Checking
                } else {
                    Phase::Sampling
                };
                self.gaze_status(value);
            }
            "flow" => c.sending = false,
            "finish" => {
                self.close_calibration();
                self.gaze_status(value);
            }
            "sample" => {
                c.capturing = false;
                c.samples += 1;
                if c.samples < 5 {
                    return;
                }
                if c.index + 1 == c.targets.len() {
                    c.phase = Phase::Finishing;
                    self.calibration_call("finish", "finish_gaze_calibration", Value::Null);
                    return;
                }
                let previous = c.targets[c.index].clone();
                c.index += 1;
                c.reset();
                let next = c.targets[c.index].clone();
                if previous["display"]["displayId"] != next["display"]["displayId"] {
                    c.phase = Phase::Transition;
                    c.transition = Some(Instant::now() + Duration::from_millis(900));
                    c.sending = true;
                    if previous["display"]["deviceId"] != next["display"]["deviceId"] {
                        self.overlay("close", &previous, None);
                        self.overlay("transition", &next, Some(&next));
                    } else {
                        self.overlay("transition", &previous, Some(&next));
                    }
                }
            }
            _ => {}
        }
    }
    pub(super) fn cancel_calibration(&mut self) {
        if self.calibration.phase == Phase::Idle {
            return;
        }
        self.close_calibration();
        self.call("gaze", "cancel_gaze_calibration", Value::Null);
    }
    fn close_calibration(&mut self) {
        self.host.input_timer(None);
        let mut closed = std::collections::BTreeSet::new();
        for target in &self.calibration.targets {
            if closed.insert(str_at(&target["display"], "deviceId")) {
                self.overlay("close", target, None);
            }
        }
        self.calibration = Calibration::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_order_is_independent_of_device_local_screen_numbers() {
        let config = json!({"layout":{"displays":{
            "x":{"deviceId":"peer","displayId":"x","logicalBounds":{"x":0},"deskRectUm":{"x":20}},
            "a":{"deviceId":"local","displayId":"a","logicalBounds":{"x":10},"deskRectUm":{"x":0}},
            "b":{"deviceId":"local","displayId":"b","logicalBounds":{"x":0},"deskRectUm":{"x":10}},
            "z":{"deviceId":"other","displayId":"z","logicalBounds":{"x":0},"deskRectUm":{"x":30}}
        }}});
        let status = json!({"displayAvailability":{"x":"Ready","z":"Offline"}});
        let targets = Calibration::targets(&config, &status, None);
        assert_eq!(targets.len(), 27);
        assert_eq!(targets[0]["screen"], 1);
        assert_eq!(targets[9]["screen"], 0);
        assert_eq!(targets[18]["screen"], 0);
        assert_eq!(Calibration::targets(&config, &status, Some("b")).len(), 9);
    }

    #[test]
    fn requires_distinct_frames_and_stable_pose_before_sampling() {
        let mut state = Calibration {
            phase: Phase::Sampling,
            ..Default::default()
        };
        let now = Instant::now();
        let mut sample = json!({"faceConfidence":0.9,"inferredFrames":1,"observation":{
            "headYaw":0,"headPitch":0,"headRoll":0,"leftEyeOpen":true,"rightEyeOpen":true,
            "gazeX":0.2,"gazeY":0.3,"gazeZ":-1
        }});
        for _ in 0..5 {
            state.observe(&sample, now);
        }
        assert!(!state.steady());
        for frame in 2..=4 {
            sample["inferredFrames"] = json!(frame);
            state.observe(&sample, now);
        }
        assert!(state.steady());
        sample["inferredFrames"] = json!(5);
        sample["observation"]["leftEyeOpen"] = json!(false);
        state.observe(&sample, now);
        assert!(!state.steady());
    }

    #[test]
    fn cancellation_ignores_late_replies_and_closes_overlays_once_per_device() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut state = State::default();
        state.host.requests = Some(tx);
        state.calibration = Calibration {
            session: "session".to_owned(),
            phase: Phase::Sampling,
            targets: vec![json!({"display":{"deviceId":"device"}}); 9],
            ..Default::default()
        };
        state.cancel_calibration();
        state.calibration_reply("cal:session:sample", Ok(json!(5)));
        assert!(state.calibration.targets.is_empty());
        let commands: Vec<_> = rx
            .try_iter()
            .filter_map(|req| match req {
                crate::protocol::Request::Call { command, .. } => Some(command),
                _ => None,
            })
            .collect();
        assert_eq!(
            commands,
            ["send_gaze_calibration_overlay", "cancel_gaze_calibration"]
        );
    }
}
