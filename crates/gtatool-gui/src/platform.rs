//! What the GUI needs from the operating system. The Windows shell implements it with common dialogs and Direct3D 11;
//! the headless harness implements it with scripted answers.
use gtacore::model::mesh;
use gtacore::texture::ImageRGBA;
use gtacore::Result;
use std::path::{Path, PathBuf};

pub struct FileFilter {
    pub label: String,
    /// "*.img;*.txd;*.dff"
    pub pattern: String,
}

impl FileFilter {
    pub fn new(label: &str, pattern: &str) -> Self {
        FileFilter { label: label.to_string(), pattern: pattern.to_string() }
    }
}

pub trait Platform {
    fn pick_open(&mut self, title: &str, filters: &[FileFilter]) -> Option<PathBuf>;
    fn pick_open_many(&mut self, title: &str, filters: &[FileFilter]) -> Vec<PathBuf>;
    fn pick_save(&mut self, title: &str, suggested_name: &str, filters: &[FileFilter], default_ext: &str) -> Option<PathBuf>;
    fn pick_folder(&mut self, title: &str) -> Option<PathBuf>;

    /// Uploads an RGBA8 image and returns the ImGui texture id (0 = failed). destroy_texture is only called between
    /// frames, never while a frame that draws the texture is still being recorded.
    fn create_texture(&mut self, image: &ImageRGBA) -> usize;
    fn destroy_texture(&mut self, id: usize);

    /// Draws a model on the GPU into a texture the platform owns. 0 = no GPU path (or it failed): the app then uses
    /// mesh::render_software. model_id changes whenever the model changes; textures_id whenever the textures do.
    fn render_model(
        &mut self,
        _model_id: u64,
        _model: &mesh::Model,
        _options: &mesh::RenderOptions,
        _textures: Option<&mesh::TextureSet>,
    ) -> usize {
        0
    }

    fn load_image(&mut self, file: &Path) -> Result<ImageRGBA>;
    fn image_size(&mut self, file: &Path) -> Option<(u32, u32)>;
    fn save_png(&mut self, file: &Path, image: &ImageRGBA) -> Result<()>;
}
