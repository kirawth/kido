//! Forms whose inputs become the fields of a struct. Use `#[derive(Modal)]` from the `kido` crate.

use crate::command::{Choice, Mentionable, OptionError};
use crate::component::{SelectValue, select_options};
use crate::custom_id::Captures;
use crate::handler::{Handler, kind};
use crate::model::component::*;
use crate::model::*;
use crate::signature::Sign;

/// A form. Written by `#[derive(Modal)]`, together with a `form` function that builds it.
pub trait Modal: Handler<Kind = kind::Modal> {
    /// Pattern of the custom ID.
    const PATTERN: &'static str;
    /// Whether the custom ID is signed.
    const SIGN: Sign = Sign::No;

    /// Reads the fields from the custom ID and the submitted inputs.
    ///
    /// `None` if the custom ID does not fit.
    fn parse(captures: Captures<'_>, inputs: Inputs<'_>) -> Option<Result<Self, OptionError>>;
}

/// Submitted inputs.
#[derive(Clone, Copy, Debug)]
pub struct Inputs<'a>(pub(crate) &'a ModalData);

impl Inputs<'_> {
    /// Reads an input.
    pub fn get<T: Input>(&self, name: &'static str) -> Result<T, OptionError> {
        T::read(self.0.get(name), &self.0.resolved).ok_or(OptionError {
            name,
            problem: "is missing or has an unexpected value",
            wrong: None,
        })
    }
}

/// How an input looks, from the attributes on its field.
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct InputStyle {
    /// Several lines of text instead of one.
    pub paragraph: bool,
    /// Shows every choice instead of a menu.
    pub expanded: bool,
    /// Text shown while the input is empty.
    pub placeholder: Option<&'static str>,
    /// Fewest characters or entries.
    pub min: Option<u32>,
    /// Most characters or entries.
    pub max: Option<u32>,
}

/// A type that can be asked for in a form.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be an input in a modal",
    label = "not an input type",
    note = "inputs can be `String`, `bool`, `Color`, enums with `#[derive(Choice)]`, `User`, `Member`, `Role`, `Channel`, \
            `Mentionable`, `Attachment`, their IDs, `Vec` of any that can be picked several times, and `Option` for \
            inputs that may stay empty"
)]
pub trait Input: Sized + Send + 'static {
    /// The component that asks for it.
    fn build(custom_id: &str, style: InputStyle, required: bool) -> AnyComponent;
    /// Reads what the user entered.
    fn read(value: Option<&ModalValue>, resolved: &ResolvedData) -> Option<Self>;
}

/// An RGB color, as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

/// Applies optional settings to a component.
macro_rules! with {
    ($component:expr $(, $setter:ident = $value:expr)* $(,)?) => {{
        let mut component = $component;
        $(if let Some(value) = $value { component = component.$setter(value); })*
        component.into()
    }};
}

impl Input for String {
    fn build(custom_id: &str, style: InputStyle, required: bool) -> AnyComponent {
        let lines = if style.paragraph { TextInputStyle::Paragraph } else { TextInputStyle::Short };
        with!(
            TextInput::new(custom_id, lines).required(required),
            min_length = style.min,
            max_length = style.max,
            placeholder = style.placeholder,
        )
    }

    fn read(value: Option<&ModalValue>, _: &ResolvedData) -> Option<Self> {
        if let Some(ModalValue::Text(text)) = value { Some(text.clone()) } else { None }
    }
}

impl Input for bool {
    fn build(custom_id: &str, _: InputStyle, _: bool) -> AnyComponent {
        Checkbox::new(custom_id).into()
    }

    fn read(value: Option<&ModalValue>, _: &ResolvedData) -> Option<Self> {
        if let Some(ModalValue::Checked(checked)) = value { Some(*checked) } else { None }
    }
}

impl Input for Color {
    fn build(custom_id: &str, _: InputStyle, required: bool) -> AnyComponent {
        ColorPicker::new(custom_id).required(required).into()
    }

    fn read(value: Option<&ModalValue>, _: &ResolvedData) -> Option<Self> {
        if let Some(ModalValue::Color(color)) = value { color.map(Self) } else { None }
    }
}

/// An input the user may leave empty.
impl<T: Input> Input for Option<T> {
    fn build(custom_id: &str, style: InputStyle, _: bool) -> AnyComponent {
        T::build(custom_id, style, false)
    }

    fn read(value: Option<&ModalValue>, resolved: &ResolvedData) -> Option<Self> {
        let empty = match value {
            None | Some(ModalValue::Choice(None) | ModalValue::Color(None)) => true,
            Some(ModalValue::Text(text)) => text.is_empty(),
            Some(ModalValue::Choices(values)) => values.is_empty(),
            Some(_) => false,
        };
        if empty { Some(None) } else { T::read(value, resolved).map(Some) }
    }
}

/// Something picked from a list, alone or several at once.
pub trait Pick: SelectValue + Send + 'static {
    /// The component to pick from. `many` allows more than one.
    fn build(custom_id: &str, style: InputStyle, required: bool, many: bool) -> AnyComponent;
}

impl<T: Pick> Input for Vec<T> {
    fn build(custom_id: &str, style: InputStyle, required: bool) -> AnyComponent {
        <T as Pick>::build(custom_id, style, required, true)
    }

    fn read(value: Option<&ModalValue>, resolved: &ResolvedData) -> Option<Self> {
        let Some(ModalValue::Choices(values)) = value else { return None };
        values.iter().map(|value| <T as SelectValue>::read(value, resolved)).collect()
    }
}

/// Reads an input that allows one entry.
fn single<T: SelectValue>(value: Option<&ModalValue>, resolved: &ResolvedData) -> Option<T> {
    match value? {
        ModalValue::Choice(Some(value)) => T::read(value, resolved),
        ModalValue::Choices(values) => T::read(values.first()?, resolved),
        _ => None,
    }
}

macro_rules! picks {
    ($($component:ident: $($ty:ty),*;)*) => {$($(
        impl Pick for $ty {
            fn build(custom_id: &str, style: InputStyle, required: bool, many: bool) -> AnyComponent {
                let (min, max) = amounts(style, many);
                with!(
                    $component::new(custom_id).required(required),
                    min_values = min,
                    max_values = max,
                    placeholder = style.placeholder,
                )
            }
        }

        impl Input for $ty {
            fn build(custom_id: &str, style: InputStyle, required: bool) -> AnyComponent {
                <$ty as Pick>::build(custom_id, style, required, false)
            }

            fn read(value: Option<&ModalValue>, resolved: &ResolvedData) -> Option<Self> {
                single(value, resolved)
            }
        }
    )*)*};
}

picks! {
    UserSelect: UserId, User, Member;
    RoleSelect: RoleId, Role;
    ChannelSelect: ChannelId, Channel;
    MentionableSelect: Mentionable;
}

/// Menus and uploads allow one entry unless told otherwise, so a list asks for as many as allowed.
fn amounts(style: InputStyle, many: bool) -> (Option<u32>, Option<u32>) {
    if many { (style.min, Some(style.max.unwrap_or(10))) } else { (None, None) }
}

impl Pick for Attachment {
    fn build(custom_id: &str, style: InputStyle, required: bool, many: bool) -> AnyComponent {
        let (min, max) = amounts(style, many);
        with!(FileUpload::new(custom_id).required(required), min_values = min, max_values = max)
    }
}

impl Input for Attachment {
    fn build(custom_id: &str, style: InputStyle, required: bool) -> AnyComponent {
        <Self as Pick>::build(custom_id, style, required, false)
    }

    fn read(value: Option<&ModalValue>, resolved: &ResolvedData) -> Option<Self> {
        single(value, resolved)
    }
}

/// Used by `#[derive(Choice)]` to make an enum work as an input.
#[doc(hidden)]
pub fn build_choice<C: Choice>(custom_id: &str, style: InputStyle, required: bool, many: bool) -> AnyComponent {
    let options = select_options::<C>();
    let count = options.len() as u32;
    let (min, max) = amounts(style, many);
    let max = max.map(|max| max.min(count));
    if !style.expanded {
        let select = StringSelect::new(custom_id, options).required(required);
        return with!(select, min_values = min, max_values = max, placeholder = style.placeholder);
    }
    if many {
        let boxes = CheckboxGroup::new(custom_id, options).required(required);
        with!(boxes, min_values = min, max_values = max)
    } else {
        RadioGroup::new(custom_id, options).required(required).into()
    }
}

#[doc(hidden)]
pub fn read_choice<C: Choice + SelectValue>(value: Option<&ModalValue>, resolved: &ResolvedData) -> Option<C> {
    single(value, resolved)
}
