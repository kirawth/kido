//! Buttons and select menus that carry typed values.
//!
//! A component is a struct with a pattern for its custom ID. The same type builds the button and
//! handles the click, so the two always fit together. Use `#[derive(Component)]` from the `kido` crate.

use std::marker::PhantomData;

use crate::command::{Choice, Mentionable};
use crate::custom_id::Captures;
use crate::handler::{Handler, kind};
use crate::model::component::*;
use crate::model::*;
pub use crate::signature::Sign;

/// A button or select menu. Written by `#[derive(Component)]`.
///
/// Users can send any custom ID they like, so check that the user is allowed to do what the values say, or let
/// Kido sign it.
pub trait Component: Handler<Kind = kind::Component> {
    /// Pattern of the custom ID.
    const PATTERN: &'static str;
    /// Whether the custom ID is signed.
    const SIGN: Sign = Sign::No;

    /// Writes the custom ID without a signature.
    #[doc(hidden)]
    fn write_id(&self) -> String;

    /// The custom ID with this value's fields. Discord allows 100 characters, checked when sending.
    fn custom_id(&self) -> String {
        const {
            assert!(
                matches!(Self::SIGN, Sign::No),
                "a component with `signed` or `owner_only` has to be signed first: `ctx.sign(component).button(..)`"
            );
        }
        self.write_id()
    }
    /// Reads the fields from a custom ID.
    fn parse(captures: Captures<'_>) -> Option<Self>;

    /// A button for the main action. Change its look with [`Button::style`].
    fn button(&self, label: impl Param<String>) -> Button {
        Button::primary(self.custom_id(), label)
    }

    /// An item in an [`OverflowMenu`].
    fn menu_item(&self, label: impl Param<String>) -> MenuActionItem {
        MenuActionItem::new(label).custom_id(self.custom_id())
    }

    /// A menu of fixed options.
    fn string_select(&self, options: impl IntoIterator<Item = SelectOption>) -> StringSelect {
        StringSelect::new(self.custom_id(), options.into_iter().collect::<Vec<_>>())
    }

    /// A menu with the variants of an enum.
    fn choice_select<C: Choice>(&self) -> StringSelect {
        self.string_select(select_options::<C>())
    }

    /// A menu of users.
    fn user_select(&self) -> UserSelect {
        UserSelect::new(self.custom_id())
    }

    /// A menu of roles.
    fn role_select(&self) -> RoleSelect {
        RoleSelect::new(self.custom_id())
    }

    /// A menu of users and roles.
    fn mentionable_select(&self) -> MentionableSelect {
        MentionableSelect::new(self.custom_id())
    }

    /// A menu of channels.
    fn channel_select(&self) -> ChannelSelect {
        ChannelSelect::new(self.custom_id())
    }
}

/// The variants of an enum as menu options.
pub(crate) fn select_options<C: Choice>() -> Vec<SelectOption> {
    let option = |choice: CommandChoice| match choice.value {
        ChoiceValue::String(value) => SelectOption::new(choice.name, value),
        ChoiceValue::Integer(value) => SelectOption::new(choice.name, value.to_string()),
        ChoiceValue::Float(value) => SelectOption::new(choice.name, value.to_string()),
    };
    C::choices().into_iter().map(option).collect()
}

/// What can be picked in a select menu.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be read from a select menu",
    note = "use `String`, an enum with `#[derive(Choice)]`, `User`, `Member`, `Role`, `Channel`, `Mentionable` or an ID"
)]
pub trait SelectValue: Sized {
    /// Reads one picked value.
    fn read(value: &str, resolved: &ResolvedData) -> Option<Self>;
}

impl SelectValue for String {
    fn read(value: &str, _: &ResolvedData) -> Option<Self> {
        Some(value.to_owned())
    }
}

macro_rules! select_values {
    ($($ty:ty: |$id:ident, $resolved:ident| $read:expr;)*) => {$(
        impl SelectValue for $ty {
            fn read(value: &str, $resolved: &ResolvedData) -> Option<Self> {
                let $id = value.parse().ok()?;
                $read
            }
        }
    )*};
}

select_values! {
    UserId: |id, _resolved| Some(id);
    RoleId: |id, _resolved| Some(id);
    ChannelId: |id, _resolved| Some(id);
    AttachmentId: |id, _resolved| Some(id);
    User: |id, resolved| resolved.users.get(&id).cloned();
    Member: |id, resolved| resolved.member(id);
    Role: |id, resolved| resolved.roles.get(&id).cloned();
    Channel: |id, resolved| resolved.channels.get(&id).cloned();
    Attachment: |id, resolved| resolved.attachments.get(&id).cloned();
    Mentionable: |id, resolved| Mentionable::find(id, resolved);
}

/// A component that was signed, from [`BaseContext::sign`](crate::context::BaseContext::sign). Make the button
/// or menu with it.
#[derive(Clone, Debug)]
pub struct Signed<C> {
    custom_id: String,
    component: PhantomData<fn() -> C>,
}

impl<C> Signed<C> {
    pub(crate) fn new(custom_id: String) -> Self {
        Self { custom_id, component: PhantomData }
    }
}

impl<C: Component> Handler for Signed<C> {
    type Middleware = C::Middleware;
    type Kind = kind::Component;
}

impl<C: Component> Component for Signed<C> {
    const PATTERN: &'static str = C::PATTERN;

    fn write_id(&self) -> String {
        self.custom_id.clone()
    }

    fn parse(_: Captures<'_>) -> Option<Self> {
        None
    }
}
