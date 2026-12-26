//! The OpenColorIO config After Effects works with: every space and view the menus offer, in one file.
//!
//! After Effects keeps a menu choice as a number, so the file has to be the same for every build: there are
//! only two, the short list and the full one ("Show all"). A show's own config is copied, with the additions.
use crate::Result;
use crate::color::{AS_IS, Library, OFF};
use ocio::config::ColorSpace;
use ocio::{ColorSpaceDirection, Config, DisplayViewTransform, Transform, TransformDirection};
use serde::Serialize;
use std::collections::BTreeMap;

pub struct AeConfig {
    pub text: String,
    /// Part of the file name.
    pub kind: &'static str,
    /// Every space in the file, to see that After Effects lists these and not an older config's.
    pub names: Vec<String>,
    /// The working space, scene_linear.
    pub linear: String,
    /// A space of the menus, and its name in the file.
    spaces: BTreeMap<String, String>,
}

/// What the script needs.
#[derive(Serialize)]
pub struct AeColor {
    pub config: String,
    pub names: Vec<String>,
    pub linear: String,
    pub display: String,
    pub view: String,
    /// Path of a file, and its space in the config; what is not in here is shown as it is.
    #[serde(skip)]
    pub files: BTreeMap<String, String>,
    /// The inverse of the view, for pictures that already look right.
    #[serde(rename = "asIs")]
    pub as_is: String,
    /// The reference movies that are not already what the view shows.
    #[serde(skip)]
    pub movies: BTreeMap<String, String>,
}

/// After Effects splits menus at `|`, and shows `/` as a folder.
fn inverse_name(display: &str, view: &str) -> String {
    format!("Graded {} - {view}", display.trim_end_matches(" - Display")).replace(['|', '/'], "-")
}

impl AeConfig {
    pub fn space(&self, id: &str) -> Option<&str> {
        self.spaces.get(id).map(String::as_str)
    }
    /// A space of bare numbers, such as Raw. No view changes it, so it is a picture shown as it is.
    pub fn data(&self, id: &str) -> bool {
        !self.spaces.contains_key(id) && self.names.iter().any(|n| n == id)
    }
}

impl Library {
    /// Whether the config made for After Effects has this space or view.
    pub fn offers(&self, id: &str, every: bool) -> bool {
        id == AS_IS || self.spaces.iter().chain(&self.views).any(|e| e.id == id && (every || e.short))
    }
    pub fn for_after_effects(&self, every: bool) -> Result<AeConfig> {
        let say = |e: ocio::Error| format!("the config for After Effects: {e}");
        let own = self.own.as_deref();
        if own.is_some_and(|p| p.to_lowercase().ends_with(".ocioz")) {
            return Err("After Effects needs the show's config unpacked: unpack the .ocioz and pick the .ocio in it, or set the view to Off".into());
        }
        let mut c = self.configs[0].create_editable_copy();
        let wanted = |id: &str| self.offers(id, every);
        // Views first, each with what it is made of.
        let mut views: Vec<(String, String)> = Vec::new();
        for e in self.views.iter().chain(&self.spaces).filter(|e| e.id != OFF && wanted(&e.id)) {
            if let Some((d, v)) = e.id.split_once(" | ").filter(|(d, v)| !views.iter().any(|x| x.0 == *d && x.1 == *v)) {
                views.push((d.into(), v.into()));
            }
        }
        // The order of the menus here, whatever the short list puts first.
        views.sort();
        if own.is_none() {
            c.clear_displays();
            c.clear_shared_views();
            c.clear_virtual_display();
            c.clear_named_transforms();
            c.clear_view_transforms();
            c.set_inactive_color_spaces("");
            for (d, v) in &views {
                let from = self.configs.iter().find(|x| x.has_view(d, v)).ok_or(format!("no view {d}, {v}"))?;
                let transform = from.display_view_transform_name(d, v);
                let space = match from.display_view_color_space_name(d, v) { s if s.eq_ignore_ascii_case("<USE_DISPLAY_NAME>") => d.as_str(), s => s };
                if let Some(t) = from.view_transform(transform) {
                    c.add_view_transform(t).map_err(say)?;
                }
                if let Some(s) = from.get_color_space(space).filter(|_| !c.has_color_space(space)) {
                    c.add_color_space(s).map_err(say)?;
                }
                c.add_display_view_full(d, v, transform, space, from.display_view_looks(d, v), "", "").map_err(say)?;
            }
            if let Some(t) = self.configs[0].default_scene_to_display_view_transform().map(|t| t.name().to_string()).filter(|t| c.view_transform(t).is_some()) {
                c.set_default_view_transform_name(&t);
            }
            for from in &self.configs[1..] {
                for i in 0..from.num_color_spaces() {
                    if let Some(s) = from.get_color_space(from.color_space_name_by_index(i)).filter(|s| !c.has_color_space(s.name())) {
                        c.add_color_space(s).map_err(say)?;
                    }
                }
            }
            if !every {
                let mut keep: Vec<String> = (0..c.num_roles()).map(|i| c.role_color_space_by_index(i).to_string()).collect();
                keep.extend(views.iter().flat_map(|(d, v)| [d.clone(), c.display_view_color_space_name(d, v).to_string()]));
                let gone: Vec<String> = c.all_color_spaces().iter().map(|s| s.name().to_string()).filter(|n| !wanted(n) && !keep.contains(n)).collect();
                gone.iter().for_each(|n| c.remove_color_space(n));
            }
            // Files come in untouched; the effects do the conversion.
            let mut rules = ocio::config::FileRules::new();
            rules.set_default_rule_color_space("Raw").map_err(say)?;
            c.set_file_rules(&rules);
            c.set_viewing_rules(&ocio::config::ViewingRules::default());
        } else {
            if c.major_version() < 2 {
                c.upgrade_to_latest_version();
            }
            absolute_paths(&mut c);
        }
        c.set_active_displays("").map_err(say)?;
        c.set_active_views("").map_err(say)?;
        let linear = c.role_color_space("scene_linear").to_string();
        let mut spaces: BTreeMap<String, String> = self.spaces.iter().filter(|e| c.get_color_space(&e.id).is_some_and(|s| !s.is_data())).map(|e| (e.id.clone(), e.id.clone())).collect();
        // A space has to be described from the config's reference; a show may not have a name for that.
        let start = match reference(&c) {
            Some(n) => n.to_string(),
            None => {
                c.add_color_space(&ColorSpace::with_name("Config reference")).map_err(say)?;
                "Config reference".into()
            }
        };
        for (display, view) in views {
            // A raw view shows bare numbers: there is nothing to undo.
            let shows = c.display_view_color_space_name(&display, &view);
            if c.get_color_space(shows).is_some_and(|s| s.is_data()) {
                spaces.insert(format!("{display} | {view}"), linear.clone());
                continue;
            }
            let name = inverse_name(&display, &view);
            if c.has_color_space(&name) {
                return Err(format!("the show's config already has a space called {name}"));
            }
            let mut s = ColorSpace::with_name(&name);
            s.set_family("Graded");
            let id = format!("{display} | {view}");
            let t = DisplayViewTransform { direction: TransformDirection::Inverse, src: start.clone(), display, view, ..Default::default() };
            s.set_transform(Some(Transform::DisplayView(t)), ColorSpaceDirection::ToReference);
            c.add_color_space(&s).map_err(say)?;
            spaces.insert(id, name);
        }
        c.validate().map_err(say)?;
        let text = c.serialize().map_err(say)?;
        Config::create_from_str(&text).and_then(|x| x.validate()).map_err(say)?;
        let names = (0..c.num_color_spaces()).map(|i| c.color_space_name_by_index(i).to_string()).collect();
        Ok(AeConfig { text, kind: if own.is_some() { "show" } else if every { "full" } else { "short" }, names, linear, spaces })
    }
}

/// The scene-referred space that is the config's own reference: it has no transform at all.
fn reference(c: &Config) -> Option<&str> {
    let scene = |s: &&ColorSpace| s.reference_space_type() == ocio::ReferenceSpaceType::Scene && !s.is_data();
    c.all_color_spaces().iter().filter(scene).find(|s| s.transform(ColorSpaceDirection::ToReference).is_none() && s.transform(ColorSpaceDirection::FromReference).is_none()).map(|s| s.name())
}

/// The copy lies somewhere else, so its look-up tables have to be found from there.
fn absolute_paths(c: &mut Config) {
    let home = std::path::absolute(c.working_dir()).unwrap_or_else(|_| c.working_dir().into());
    let mut all: Vec<String> = (0..c.num_search_paths()).map(|i| home.join(c.search_path_by_index(i)).to_string_lossy().replace('\\', "/")).collect();
    if all.is_empty() {
        all.push(home.to_string_lossy().replace('\\', "/"));
    }
    // One path alone is written as text and split at the colon of its drive when read; a list is not.
    if all.len() == 1 {
        all.push(all[0].clone());
    }
    c.clear_search_paths();
    all.iter().for_each(|p| c.add_search_path(p));
}
