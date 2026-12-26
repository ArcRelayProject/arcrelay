//! The OS keeps the click-through surface and stacking order next to its
//! protected target. Rune draws only the centered, transparent content once.
//! Neither desktop capture nor a copy of the protected pixels is required.
use crate::auxiliary::{c, guide_icon, label};
use rune::{
    Cx, El, Env, Runtime, col,
    render::cpu_boot::{CpuPainter, Scene, Target},
};
use std::{cell::RefCell, rc::Rc};

#[derive(Default, PartialEq, Eq)]
struct Badge {
    name: String,
    solid: bool,
    compact: bool,
}

pub struct MaskPixels {
    pub width: u32,
    pub height: u32,
    pub premultiplied_bgra: Vec<u8>,
}

type Cache = Option<(Badge, Rc<MaskPixels>)>;
thread_local! {static CACHE:RefCell<Cache>=const{RefCell::new(None)};}

fn view(badge: &Badge, _: &mut Cx<Badge>) -> El {
    let mut root = col().center().w_full().h_full();
    if badge.compact {
        return root.child(guide_icon(56.));
    }
    let title = if badge.solid {
        c("#ffffff")
    } else {
        c("#1f1f21")
    };
    let subtitle = if badge.solid {
        c("#d3d3d6")
    } else {
        c("#808084")
    };
    let shortcut = if cfg!(target_os = "macos") {
        "⌘⇧U"
    } else {
        "Ctrl+Shift+U"
    };
    root = root
        .gap(8.)
        .child(guide_icon(72.))
        .child(label("隐私内容已隐藏", 20., 700., title))
        .child(label(
            format!("{} 已由 ArcRelay 投屏隐私模式保护", badge.name),
            12.,
            400.,
            subtitle,
        ))
        .child(label(
            format!("按 {shortcut} 解锁当前应用 · 鼠标可直接操作下层窗口"),
            12.,
            400.,
            subtitle,
        ));
    root
}

pub fn privacy_badge(name: &str, solid: bool, compact: bool) -> Option<Rc<MaskPixels>> {
    let key = Badge {
        name: name.chars().take(64).collect(),
        solid,
        compact,
    };
    if let Some(hit) = CACHE.with_borrow(|cache| {
        cache
            .as_ref()
            .filter(|(k, _)| k == &key)
            .map(|(_, p)| p.clone())
    }) {
        return Some(hit);
    }
    let (width, height) = if compact { (112, 112) } else { (1040, 352) };
    let mut rt = Runtime::new(
        key,
        view,
        (width as f32 / 2., height as f32 / 2.),
        Env {
            system_dark: solid,
            scale: 2.,
        },
    );
    rt.set_transparent(true);
    let mut painter = CpuPainter::new(1);
    rune::render::cpu_boot::attach_text(&mut rt.core_mut().text.atlas);
    rt.frame(0.);
    let core = rt.core_mut();
    painter.fill_masks(&mut core.text.atlas);
    let scene = Scene::new(
        &core.instances,
        &core.text.atlas,
        &core.images,
        (width, height),
        core.clear_color_for([width as f32, height as f32]),
    )
    .spatial_nodes(core.spatial_nodes())
    .srgb_blend(core.srgb_blend());
    let mut bytes = vec![0u8; (width * height * 4) as usize];
    painter
        .paint(&scene, &mut Target::new(&mut bytes, width, height))
        .ok()?;
    let pixels = Rc::new(MaskPixels {
        width,
        height,
        premultiplied_bgra: bytes,
    });
    CACHE.with_borrow_mut(|cache| *cache = Some((std::mem::take(&mut rt.state), pixels.clone())));
    Some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn privacy_content_is_a_transparent_rune_layer() {
        let pixels = privacy_badge("ArcRelay", true, false).unwrap();
        assert_eq!(pixels.premultiplied_bgra[3], 0);
        assert!(
            pixels
                .premultiplied_bgra
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[3] > 127)
        );
        assert!(Rc::ptr_eq(
            &pixels,
            &privacy_badge("ArcRelay", true, false).unwrap()
        ));
    }
}
