use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct SystemAppearanceState {
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub transparency_enabled: bool,
}

pub fn query_system_appearance() -> SystemAppearanceState {
    SystemAppearanceState {
        reduced_motion: false,
        high_contrast: false,
        transparency_enabled: true,
    }
}
