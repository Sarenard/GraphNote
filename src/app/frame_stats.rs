use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const SAMPLE: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct FrameStats {
    frame: Option<u64>,
    starts: VecDeque<Instant>,
    render_ms: Option<f32>,
}

impl FrameStats {
    pub(super) fn update(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let frame_number = ctx.cumulative_frame_nr();
        if self.frame == Some(frame_number) {
            return;
        }
        self.frame = Some(frame_number);
        let now = Instant::now();
        while self
            .starts
            .front()
            .is_some_and(|start| now.duration_since(*start) >= SAMPLE)
        {
            self.starts.pop_front();
        }
        self.starts.push_back(now);
        self.render_ms = frame.info().cpu_usage.map(|seconds| seconds * 1_000.0);
        if self.fps() != 0 {
            ctx.request_repaint_after(SAMPLE);
        }
    }

    fn fps(&self) -> usize {
        self.starts.len().saturating_sub(1)
    }

    pub(super) fn label(&self) -> String {
        let time = self
            .render_ms
            .map_or("— ms".to_owned(), |ms| format!("{ms:.2} ms"));
        format!("{} FPS  ·  {time}", self.fps())
    }
}
