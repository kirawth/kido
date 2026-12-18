use super::{AnyId, ImageData, Patch};

/// What a builder method accepts for a field of type `T`.
///
/// It exists so `"text"`, `[a, b]` and number literals all work without conversions.
pub trait Param<T> {
    /// Converts to the field's type.
    fn param(self) -> T;
}

impl<T> Param<T> for T {
    fn param(self) -> T {
        self
    }
}

impl Param<String> for &str {
    fn param(self) -> String {
        self.to_owned()
    }
}

impl Param<String> for &String {
    fn param(self) -> String {
        self.clone()
    }
}

impl<T, U: Param<T>, const N: usize> Param<Vec<T>> for [U; N] {
    fn param(self) -> Vec<T> {
        self.into_iter().map(Param::param).collect()
    }
}

impl<T> Param<Patch<T>> for Option<T> {
    fn param(self) -> Patch<T> {
        self.map_or(Patch::Null, Patch::Set)
    }
}

macro_rules! patch_param {
    ($($ty:ty),* $(,)?) => {
        $(impl Param<Patch<$ty>> for $ty {
            fn param(self) -> Patch<$ty> {
                Patch::Set(self)
            }
        })*
    };
}
pub(crate) use patch_param;

patch_param!(String, bool, u32, i32, f64, u8, ImageData, AnyId);

impl Param<Patch<String>> for &str {
    fn param(self) -> Patch<String> {
        Patch::Set(self.to_owned())
    }
}

impl<T> Param<Patch<Vec<T>>> for Vec<T> {
    fn param(self) -> Patch<Vec<T>> {
        Patch::Set(self)
    }
}

impl<T, U: Param<T>, const N: usize> Param<Patch<Vec<T>>> for [U; N] {
    fn param(self) -> Patch<Vec<T>> {
        Patch::Set(self.param())
    }
}
