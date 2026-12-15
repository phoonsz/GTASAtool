//! The texture name editor.
use crate::app::App;
use crate::im;
use crate::text::T;

impl App {
    /// One edit box per texture the shown model asks for.
    pub(crate) fn draw_texture_renames(&mut self) {
        if !self.have_model || !self.dff_selected() {
            return;
        }
        if self.renames.names.0 != self.model_id {
            let names = self.model.texture_names();
            self.renames.names = (self.model_id, names.into_iter().map(|n| (n.clone(), n)).collect());
        }
        if self.renames.names.1.is_empty() {
            return;
        }
        im::separator_text(self.t(T::TextureNamesTitle));
        im::text_disabled(self.t(T::TextureNamesHint));
        for (i, (old, new)) in self.renames.names.1.iter_mut().enumerate() {
            im::set_next_item_width(190.0);
            im::input_text(&format!("##tex{i}"), None, new, 32, 0);
            im::same_line();
            im::text_disabled(old);
        }
        if im::button(self.t(T::TextureNamesApply)) {
            self.defer(App::apply_texture_renames);
        }
    }
}
