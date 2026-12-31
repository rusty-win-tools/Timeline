// The shared timeline model only needs the text matcher, not its original GUI framework.
extern crate self as pulse_ui;

#[path = r"..\..\..\src\model.rs"]
pub mod model;

pub struct TextFilter(String);

impl TextFilter {
    pub fn new(query: &str) -> Self {
        Self(query.to_lowercase())
    }

    pub fn matches(&mut self, text: &str) -> bool {
        self.0.is_empty() || text.to_lowercase().contains(&self.0)
    }
}

impl Default for model::Library {
    fn default() -> Self {
        Self::new()
    }
}
