//! Periscope: pictures and films from the camera
mod camera;
#[cfg(test)]
mod walk;

use coral::{app, store};

fn main() {
    app::args("reef-periscope   pictures and films from the camera");
    store::adopt(
        &store::state_home().join("shell-apps/camera-window.json"),
        &store::state_dir("periscope").join("window.json"),
    );
    app::run("periscope", 960., 720., camera::Camera::new)
}
