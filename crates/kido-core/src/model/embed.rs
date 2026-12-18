use super::{Embed, EmbedAuthor, EmbedField, EmbedFooter, EmbedMedia, Param, Timestamp};

/// Builder methods.
///
/// ```
/// use kido_core::model::Embed;
///
/// let embed = Embed::new().title("Ticket closed").description("Thanks for reaching out.").color(0xFFD23F);
/// assert_eq!(embed.title.as_deref(), Some("Ticket closed"));
/// ```
impl Embed {
    /// An empty embed.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the title, up to 256 characters.
    pub fn title(mut self, title: impl Param<String>) -> Self {
        self.title = Some(title.param());
        self
    }

    /// Sets the text, up to 4096 characters.
    pub fn description(mut self, description: impl Param<String>) -> Self {
        self.description = Some(description.param());
        self
    }

    /// Links the title.
    pub fn url(mut self, url: impl Param<String>) -> Self {
        self.url = Some(url.param());
        self
    }

    /// Sets the accent color as `0xRRGGBB`.
    pub fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets the time shown next to the footer.
    pub fn timestamp(mut self, timestamp: Timestamp) -> Self {
        self.timestamp = Some(timestamp);
        self
    }

    /// Adds a field on its own line. An embed holds up to 25 fields.
    pub fn field(self, name: impl Param<String>, value: impl Param<String>) -> Self {
        self.push_field(name.param(), value.param(), false)
    }

    /// Adds a field that shares its line with other inline fields.
    pub fn inline_field(self, name: impl Param<String>, value: impl Param<String>) -> Self {
        self.push_field(name.param(), value.param(), true)
    }

    fn push_field(mut self, name: String, value: String, inline: bool) -> Self {
        self.fields.push(EmbedField { name, value, inline });
        self
    }

    /// Sets the author line.
    pub fn author(mut self, name: impl Param<String>, icon_url: Option<String>) -> Self {
        self.author = Some(EmbedAuthor { name: name.param(), icon_url, ..Default::default() });
        self
    }

    /// Sets the footer.
    pub fn footer(mut self, text: impl Param<String>) -> Self {
        self.footer = Some(EmbedFooter { text: text.param(), ..Default::default() });
        self
    }

    /// Sets the large image. `attachment://name.png` refers to an uploaded file.
    pub fn image(mut self, url: impl Param<String>) -> Self {
        self.image = Some(EmbedMedia { url: Some(url.param()), ..Default::default() });
        self
    }

    /// Sets the small image in the corner.
    pub fn thumbnail(mut self, url: impl Param<String>) -> Self {
        self.thumbnail = Some(EmbedMedia { url: Some(url.param()), ..Default::default() });
        self
    }
}
