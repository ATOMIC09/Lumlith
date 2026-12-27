//! What the preview does for the saved views: the camera's way to one, and what their box asks
//! for.

use std::sync::Arc;

use eframe::egui;
use project::SceneFile;

use super::{BoxOf, PreviewScreen};
use crate::box_settings::BoxSettings;
use crate::preview_column::Aside;
use crate::{switch, views, views_box};

/// A glide of the camera to a saved view.
pub(super) struct Glide {
    from: views::Pose,
    to: views::Pose,
    began: f64,
}

impl PreviewScreen {
    /// The saved view the camera of `scene` stands in.
    pub(super) fn marked(
        &self,
        settings: &BoxSettings,
        scene: &SceneFile,
        of: BoxOf,
    ) -> Option<usize> {
        let fov = (!settings.panorama).then(|| flat_fov(settings, &self.world.named, of));
        views::standing_in(&settings.views, &scene.camera, fov)
    }

    /// Does what the box of the views asks for.
    pub(super) fn act(
        &mut self,
        ctx: &egui::Context,
        asked: views_box::Asked,
        settings: &mut BoxSettings,
        scene: &SceneFile,
        of: BoxOf,
        aside: &Aside<'_>,
    ) {
        match asked {
            views_box::Asked::Save => {
                if settings.views.len() < views::MOST {
                    let name = views::free_name(&settings.views);
                    let fov = flat_fov(settings, &self.world.named, of);
                    let view = views::view_from(name, &scene.camera, fov);
                    settings.views.push(view);
                }
            }
            views_box::Asked::Go(n) => {
                let now = ctx.input(|i| i.time);
                self.go_to_view(n, settings, scene, of, now);
            }
            views_box::Asked::Remove(n) => {
                if n < settings.views.len() {
                    settings.views.remove(n);
                }
            }
            views_box::Asked::Rename(n, name) => rename(settings, n, name),
            views_box::Asked::RenderAll => self.render_all(ctx, scene, aside),
        }
    }

    /// Sets out for view `n`: a glide where it is near, else a jump.
    fn go_to_view(
        &mut self,
        n: usize,
        settings: &mut BoxSettings,
        scene: &SceneFile,
        of: BoxOf,
        now: f64,
    ) {
        let Some(view) = settings.views.get(n).cloned() else {
            return;
        };
        let Some(there) = scene.view_scene(n) else {
            return;
        };
        let fov = flat_fov(settings, &self.world.named, of);
        // A 360 picture stays one, and its field of view is not seen.
        let to_fov = if settings.panorama {
            fov
        } else {
            view.field_of_view
        };
        self.around = None;
        settings.sharp_at = view.sharp_at;
        self.glide = Some(Glide {
            from: (scene.camera, fov),
            to: (there.camera, to_fov),
            began: now,
        });
        if !views::glides(scene.camera.eye, view.position) {
            self.glide_on(settings, now + views::GLIDE);
        }
    }

    /// Takes the camera along its glide; false if there is none.
    pub(super) fn glide_on(&mut self, settings: &mut BoxSettings, now: f64) -> bool {
        let Some(glide) = &self.glide else {
            return false;
        };
        let t = (now - glide.began) / views::GLIDE;
        let (mut camera, fov) = views::between(glide.from, glide.to, t);
        camera.blur = settings.blur;
        camera.sharp_at = settings.sharp_at;
        settings.camera = Some(camera);
        // Set only where it differs, so that the scene is not changed for nothing.
        if glide.from.1 != glide.to.1 {
            settings.fov = Some(fov);
        }
        if t >= 1.0 {
            self.glide = None;
        }
        true
    }

    /// Adds a render of every view to the queue, in the order of the list.
    fn render_all(&mut self, ctx: &egui::Context, scene: &SceneFile, aside: &Aside<'_>) {
        let Some(folder) = aside.saving.folder() else {
            return;
        };
        let remove_noise = switch::remove_noise(ctx);
        let base = aside.scene_name.unwrap_or(aside.name);
        for (n, there, name) in views::renders(scene, base) {
            let order = (there, remove_noise, switch::render_file(ctx));
            let world = Arc::clone(aside.world);
            let (id, queue) = aside
                .renders
                .add(order, aside.name, Some(&name), folder, world);
            if let Some((picture, _)) = self.views.picture(scene, n) {
                queue.set_picture(id, Arc::clone(picture));
            }
        }
    }
}

/// The field of view of the flat picture of the box `of`, also while the 360 one is shown.
fn flat_fov(settings: &BoxSettings, world: &str, of: BoxOf) -> f64 {
    let flat = BoxSettings {
        panorama: false,
        ..settings.clone()
    };
    views::fov_of(&flat.scene(world, of.0, of.1))
}

/// Gives view `n` another name, unless nothing but spaces was typed.
pub(super) fn rename(settings: &mut BoxSettings, n: usize, name: String) {
    if let Some(view) = settings.views.get_mut(n)
        && !name.trim().is_empty()
    {
        view.name = name;
    }
}
