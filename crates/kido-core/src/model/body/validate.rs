use std::fmt::Display;

use super::*;
use crate::model::component::*;

const MESSAGE_COMPONENTS: usize = 40;
const LAYOUT_TEXT: usize = 4000;
const EMBED_TEXT: usize = 6000;

/// A message or modal breaks one of Discord's limits. Nothing was sent.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{path} {problem}")]
pub struct ValidationError {
    path: String,
    problem: String,
}

impl ValidationError {
    pub(crate) fn new(path: impl Display, problem: impl Display) -> Self {
        Self { path: path.to_string(), problem: problem.to_string() }
    }

    /// Where the problem is, such as `components[0].components[2].label`.
    pub fn path(&self) -> &str {
        &self.path
    }
}

type Result = std::result::Result<(), ValidationError>;

/// Checks that a text has between `min` and `max` characters.
fn length(path: impl Display, text: &str, min: usize, max: usize) -> Result {
    // Discord counts UTF-16 units in some places and characters in others. Characters never reject
    // a text that Discord would accept.
    let count = text.chars().count();
    match count {
        _ if count > max => Err(ValidationError::new(path, format!("has {count} characters, the limit is {max}"))),
        0 if min > 0 => Err(ValidationError::new(path, "is empty")),
        _ if count < min => Err(ValidationError::new(path, format!("has {count} characters, the minimum is {min}"))),
        _ => Ok(()),
    }
}

fn optional(path: impl Display, text: Option<&String>, max: usize) -> Result {
    text.map_or(Ok(()), |text| length(path, text, 0, max))
}

fn count(path: impl Display, count: usize, min: usize, max: usize) -> Result {
    if (min..=max).contains(&count) {
        return Ok(());
    }
    Err(ValidationError::new(path, format!("has {count} entries, it needs {min} to {max}")))
}

pub(super) fn validate_message(
    content: Option<&str>,
    embeds: &[Embed],
    components: &[AnyComponent],
    flags: MessageFlags,
    classic: bool,
) -> Result {
    if let Some(content) = content {
        length("content", content, 0, 2000)?;
    }
    count("embeds", embeds.len(), 0, 10)?;
    embeds.iter().enumerate().try_for_each(|(index, embed)| validate_embed(&format!("embeds[{index}]"), embed))?;

    let letters = embeds.iter().map(embed_letters).sum::<usize>();
    if letters > EMBED_TEXT {
        let problem = format!("have {letters} characters in total, the limit is {EMBED_TEXT}");
        return Err(ValidationError::new("embeds", problem));
    }

    let layout = flags.contains(MessageFlags::IS_COMPONENTS_V2);
    if layout && classic {
        return Err(ValidationError::new(
            "components",
            "use the layout system, which cannot be combined with content, embeds, polls or stickers; put the text in a TextDisplay",
        ));
    }
    if !layout {
        count("components", components.len(), 0, 5)?;
    }
    let mut totals = Totals::default();
    components
        .iter()
        .enumerate()
        .try_for_each(|(index, component)| totals.check(&format!("components[{index}]"), component, Parent::Message))?;
    if totals.components > MESSAGE_COMPONENTS {
        return Err(ValidationError::new(
            "components",
            format!("has {} components in total, the limit is {MESSAGE_COMPONENTS}", totals.components),
        ));
    }
    if totals.text > LAYOUT_TEXT {
        return Err(ValidationError::new(
            "components",
            format!("has {} characters of text in total, the limit is {LAYOUT_TEXT}", totals.text),
        ));
    }
    Ok(())
}

/// What Discord counts for the limit of all embeds together.
fn embed_letters(embed: &Embed) -> usize {
    let count = |text: &str| text.chars().count();
    let texts = [
        embed.title.as_deref(),
        embed.description.as_deref(),
        embed.footer.as_ref().map(|footer| footer.text.as_str()),
        embed.author.as_ref().map(|author| author.name.as_str()),
    ];
    let fields = embed.fields.iter().map(|field| count(&field.name) + count(&field.value));
    texts.into_iter().flatten().map(count).chain(fields).sum()
}

fn validate_embed(path: &str, embed: &Embed) -> Result {
    optional(format!("{path}.title"), embed.title.as_ref(), 256)?;
    optional(format!("{path}.description"), embed.description.as_ref(), 4096)?;
    count(format!("{path}.fields"), embed.fields.len(), 0, 25)?;
    for (index, field) in embed.fields.iter().enumerate() {
        length(format!("{path}.fields[{index}].name"), &field.name, 1, 256)?;
        length(format!("{path}.fields[{index}].value"), &field.value, 1, 1024)?;
    }
    optional(format!("{path}.footer.text"), embed.footer.as_ref().map(|footer| &footer.text), 2048)?;
    optional(format!("{path}.author.name"), embed.author.as_ref().map(|author| &author.name), 256)
}

pub(crate) fn validate_modal(form: &ModalForm) -> Result {
    length("custom_id", &form.custom_id, 1, 100)?;
    length("title", &form.title, 1, 45)?;
    count("components", form.components.len(), 1, 5)?;
    let mut totals = Totals::default();
    form.components
        .iter()
        .enumerate()
        .try_for_each(|(index, component)| totals.check(&format!("components[{index}]"), component, Parent::Modal))
}

#[derive(Clone, Copy, PartialEq)]
enum Parent {
    Message,
    Modal,
    ActionRow,
    Section,
    Accessory,
    Container,
    Collapsible,
    MenuGroup,
    Label,
}

impl Parent {
    fn name(self) -> &'static str {
        match self {
            Self::Message => "a message",
            Self::Modal => "a modal",
            Self::ActionRow => "an ActionRow",
            Self::Section => "a Section",
            Self::Accessory => "a Section's accessory",
            Self::Container => "a Container",
            Self::Collapsible => "a Collapsible",
            Self::MenuGroup => "an OverflowMenu",
            Self::Label => "a Label",
        }
    }

    /// Whether the component reference allows this child here.
    fn allows(self, child: &AnyComponent) -> bool {
        use AnyComponent as C;
        match self {
            _ if matches!(child, C::Unknown(_)) => true,
            Self::Message => matches!(
                child,
                C::ActionRow(_)
                    | C::Section(_)
                    | C::TextDisplay(_)
                    | C::MediaGallery(_)
                    | C::FileDisplay(_)
                    | C::Separator(_)
                    | C::Container(_)
                    | C::Collapsible(_)
            ),
            Self::Container => !matches!(child, C::Container(_)) && Self::Message.allows(child),
            Self::Collapsible => !matches!(child, C::Collapsible(_)) && Self::Container.allows(child),
            Self::Modal => matches!(child, C::Label(_) | C::TextDisplay(_) | C::ActionRow(_)),
            Self::ActionRow => matches!(
                child,
                C::Button(_)
                    | C::OverflowMenu(_)
                    | C::StringSelect(_)
                    | C::UserSelect(_)
                    | C::RoleSelect(_)
                    | C::MentionableSelect(_)
                    | C::ChannelSelect(_)
                    | C::TextInput(_)
            ),
            Self::Section => matches!(child, C::TextDisplay(_)),
            Self::Accessory => matches!(child, C::Button(_) | C::Thumbnail(_) | C::OverflowMenu(_)),
            Self::MenuGroup => matches!(child, C::MenuActionItem(_)),
            Self::Label => matches!(
                child,
                C::TextInput(_)
                    | C::StringSelect(_)
                    | C::UserSelect(_)
                    | C::RoleSelect(_)
                    | C::MentionableSelect(_)
                    | C::ChannelSelect(_)
                    | C::FileUpload(_)
                    | C::RadioGroup(_)
                    | C::CheckboxGroup(_)
                    | C::Checkbox(_)
                    | C::ColorPicker(_)
            ),
        }
    }
}

#[derive(Default)]
struct Totals {
    components: usize,
    text: usize,
}

impl Totals {
    fn children(&mut self, path: &str, children: &[AnyComponent], parent: Parent, min: usize, max: usize) -> Result {
        let path = format!("{path}.components");
        count(&path, children.len(), min, max)?;
        children
            .iter()
            .enumerate()
            .try_for_each(|(index, child)| self.check(&format!("{path}[{index}]"), child, parent))
    }

    fn check(&mut self, path: &str, component: &AnyComponent, parent: Parent) -> Result {
        if !parent.allows(component) {
            return Err(ValidationError::new(
                path,
                format!("is a component that cannot be placed in {}", parent.name()),
            ));
        }
        self.components += 1;
        let at = |field: &str| format!("{path}.{field}");
        let options = |options: &[SelectOption], min, max| {
            count(at("options"), options.len(), min, max)?;
            options.iter().enumerate().try_for_each(|(index, option)| {
                length(at(&format!("options[{index}].label")), &option.label, 1, 100)?;
                length(at(&format!("options[{index}].value")), &option.value, 1, 100)?;
                optional(at(&format!("options[{index}].description")), option.description.as_ref(), 100)
            })
        };
        let media = |field: &str, media: &Media, description: Option<&String>| {
            length(at(&format!("{field}.url")), &media.url, 1, 2048)?;
            optional(at("description"), description, 1024)
        };
        macro_rules! select {
            ($select:expr) => {{
                length(at("custom_id"), &$select.custom_id, 1, 100)?;
                optional(at("placeholder"), $select.placeholder.as_ref(), 150)
            }};
        }
        match component {
            AnyComponent::ActionRow(row) => {
                self.children(path, &row.components, Parent::ActionRow, 1, 5)?;
                let single = |child: &AnyComponent| {
                    !matches!(child, AnyComponent::Button(_) | AnyComponent::OverflowMenu(_) | AnyComponent::Unknown(_))
                };
                if row.components.len() > 1 && row.components.iter().any(single) {
                    return Err(ValidationError::new(
                        path,
                        "holds a select menu or text input, which needs a row of its own",
                    ));
                }
                Ok(())
            }
            AnyComponent::Button(button) => {
                optional(at("label"), button.label.as_ref(), 80)?;
                optional(at("url"), button.url.as_ref(), 512)?;
                match button.style.unwrap_or_default() {
                    ButtonStyle::Link if button.url.is_none() => {
                        Err(ValidationError::new(path, "is a link button without a url"))
                    }
                    ButtonStyle::Premium if button.sku_id.is_none() => {
                        Err(ValidationError::new(path, "is a premium button without a sku_id"))
                    }
                    ButtonStyle::Link | ButtonStyle::Premium | ButtonStyle::Unknown(_) => Ok(()),
                    _ => length(at("custom_id"), button.custom_id.as_deref().unwrap_or_default(), 1, 100),
                }
            }
            AnyComponent::StringSelect(select) => {
                select!(select)?;
                options(&select.options, 1, 25)
            }
            AnyComponent::UserSelect(select) => select!(select),
            AnyComponent::RoleSelect(select) => select!(select),
            AnyComponent::MentionableSelect(select) => select!(select),
            AnyComponent::ChannelSelect(select) => select!(select),
            AnyComponent::TextInput(input) => {
                length(at("custom_id"), &input.custom_id, 1, 100)?;
                optional(at("placeholder"), input.placeholder.as_ref(), 100)?;
                optional(at("value"), input.value.as_ref(), 4000)
            }
            AnyComponent::Section(section) => {
                self.children(path, &section.components, Parent::Section, 1, 3)?;
                self.check(&at("accessory"), &section.accessory, Parent::Accessory)
            }
            AnyComponent::TextDisplay(text) => {
                self.text += text.content.chars().count();
                length(at("content"), &text.content, 1, LAYOUT_TEXT)
            }
            AnyComponent::Thumbnail(thumbnail) => media("media", &thumbnail.media, thumbnail.description.as_ref()),
            AnyComponent::MediaGallery(gallery) => {
                count(at("items"), gallery.items.len(), 1, 10)?;
                gallery.items.iter().try_for_each(|item| media("items", &item.media, item.description.as_ref()))
            }
            AnyComponent::FileDisplay(file) if !file.file.url.starts_with("attachment://") => {
                Err(ValidationError::new(at("file.url"), "has to start with attachment://"))
            }
            AnyComponent::Container(container) => {
                self.children(path, &container.components, Parent::Container, 1, MESSAGE_COMPONENTS)
            }
            AnyComponent::Collapsible(collapsible) => {
                count(at("items"), collapsible.items.len(), 1, 10)?;
                collapsible.items.iter().enumerate().try_for_each(|(index, item)| {
                    let path = at(&format!("items[{index}]"));
                    length(format!("{path}.label"), &item.label, 1, 100)?;
                    optional(format!("{path}.description"), item.description.as_ref(), 100)?;
                    self.children(&path, &item.components, Parent::Collapsible, 1, MESSAGE_COMPONENTS)
                })
            }
            AnyComponent::OverflowMenu(menu) => {
                count(at("groups"), menu.groups.len(), 1, 8)?;
                count(at("groups"), menu.groups.iter().map(|group| group.components.len()).sum(), 1, 8)?;
                menu.groups.iter().enumerate().try_for_each(|(index, group)| {
                    let path = at(&format!("groups[{index}]"));
                    optional(format!("{path}.label"), group.label.as_ref(), 80)?;
                    self.children(&path, &group.components, Parent::MenuGroup, 1, 8)
                })
            }
            AnyComponent::MenuActionItem(item) => {
                length(at("label"), &item.label, 1, 80)?;
                optional(at("description"), item.description.as_ref(), 100)?;
                if item.style == Some(MenuItemStyle::Link) {
                    return length(at("url"), item.url.as_deref().unwrap_or_default(), 1, 512);
                }
                length(at("custom_id"), item.custom_id.as_deref().unwrap_or_default(), 1, 100)
            }
            AnyComponent::Label(label) => {
                length(at("label"), &label.label, 1, 45)?;
                optional(at("description"), label.description.as_ref(), 100)?;
                match &label.component {
                    Some(input) => self.check(&at("component"), input, Parent::Label),
                    None => Err(ValidationError::new(path, "is a label without an input")),
                }
            }
            AnyComponent::FileUpload(upload) => {
                count(at("file_types"), upload.file_types.as_ref().map_or(0, Vec::len), 0, 10)?;
                length(at("custom_id"), &upload.custom_id, 1, 100)
            }
            AnyComponent::RadioGroup(group) => {
                length(at("custom_id"), &group.custom_id, 1, 100)?;
                options(&group.options, 2, 10)
            }
            AnyComponent::CheckboxGroup(group) => {
                length(at("custom_id"), &group.custom_id, 1, 100)?;
                options(&group.options, 1, 10)
            }
            AnyComponent::Checkbox(checkbox) => length(at("custom_id"), &checkbox.custom_id, 1, 100),
            AnyComponent::ColorPicker(picker) => length(at("custom_id"), &picker.custom_id, 1, 100),
            AnyComponent::FileDisplay(_) | AnyComponent::Separator(_) | AnyComponent::Unknown(_) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(message: impl Into<CreateMessage>) -> String {
        message.into().prepare().unwrap_err().to_string()
    }

    #[test]
    fn layouts_set_the_flag_and_classic_messages_do_not() {
        let mut layout = CreateMessage::from(Container::new().child("Hello"));
        layout.prepare().unwrap();
        assert!(layout.flags.contains(MessageFlags::IS_COMPONENTS_V2));

        let mut classic = CreateMessage::new().content("Hi").component(ActionRow::new([Button::primary("a", "A")]));
        classic.prepare().unwrap();
        assert!(classic.flags.is_empty());
    }

    #[test]
    fn errors_name_the_place_and_the_limit() {
        let long = "x".repeat(101);
        let row = ActionRow::new([Button::primary("ok", "ok"), Button::primary(long, "b")]);
        assert_eq!(error(row), "components[0].components[1].custom_id has 101 characters, the limit is 100");
        assert_eq!(
            error(Container::new().child(Container::new().child("x"))),
            "components[0].components[0] is a component that cannot be placed in a Container"
        );
        assert!(
            error(CreateMessage::from("text").component(TextDisplay::new("more")))
                .contains("cannot be combined with content")
        );
        let many = (0..41).fold(CreateMessage::new(), |message, _| message.component(Separator::new()));
        assert_eq!(error(many), "components has 41 components in total, the limit is 40");
    }

    #[test]
    fn embeds_share_a_limit() {
        let embed = || Embed::new().title("x".repeat(100)).description("y".repeat(2900));
        let two = CreateMessage::new().embed(embed()).embed(embed());
        assert_eq!(two.check(), Ok(()));
        assert_eq!(
            error(two.embed(Embed::new().title("z"))),
            "embeds have 6001 characters in total, the limit is 6000"
        );
    }

    #[test]
    fn buttons_can_be_switched_off_everywhere() {
        let buttons = [Button::primary("a", "A"), Button::link("https://kido.h4sib.pro", "B")];
        let message = CreateMessage::from(Container::new().child(ActionRow::new(buttons)));
        let AnyComponent::Container(container) = &message.disabled().components[0] else { panic!() };
        let AnyComponent::ActionRow(row) = &container.components[0] else { panic!() };
        let off = |index: usize| matches!(&row.components[index], AnyComponent::Button(button) if button.disabled == Some(true));
        assert_eq!((off(0), off(1)), (true, false));
    }

    #[test]
    fn a_select_needs_its_own_row() {
        let row = ActionRow::new([AnyComponent::from(Button::primary("a", "A")), UserSelect::new("b").into()]);
        assert!(error(row).contains("a row of its own"));
    }
}
