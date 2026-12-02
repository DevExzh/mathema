//! Each fixed-width v2 record has one field list for its host encoder and
//! the inlined, unaligned little-endian accessors emitted into the renderer.
use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;

macro_rules! records {
    ($($record:ident { $($field:ident: $ty:ident),+ })+) => {
        $(
            pub struct $record { $(pub $field: $ty),+ }

            impl $record {
                pub const SIZE: usize = 0 $(+ size_of::<$ty>())+;

                pub fn write(&self, out: &mut Vec<u8>) {
                    $(out.extend(self.$field.to_le_bytes());)+
                }
            }
        )+

        pub fn readers() -> TokenStream {
            let ident = |s| Ident::new(s, Span::call_site());
            let mut types = TokenStream::new();
            $({
                let name = ident(stringify!($record));
                let mut fields = TokenStream::new();
                let mut at = 0usize;
                $(
                    let field = ident(stringify!($field));
                    let ty = ident(stringify!($ty));
                    fields.extend(quote! {
                        #[inline]
                        pub const fn #field(self) -> #ty {
                            #ty::from_le_bytes(bytes(self.0 + #at))
                        }
                    });
                    at += size_of::<$ty>();
                )+
                let size = $record::SIZE;
                debug_assert_eq!(size, at);
                types.extend(quote! {
                    #[derive(Clone, Copy, Debug)]
                    pub struct #name(pub usize);
                    impl #name {
                        pub const SIZE: usize = #size;
                        #fields
                    }
                });
            })+
            quote! {
                #[allow(dead_code)]
                mod records {
                    #[inline]
                    pub(super) const fn bytes<const N: usize>(at: usize) -> [u8; N] {
                        *super::MATHEMA_FONT_DATA.split_at(at).1.first_chunk::<N>()
                            .expect("validated Mathema record")
                    }
                    #types
                }
            }
        }
    };
}

records! {
    FaceDesc { upem: u16, glyph_count: u16, glyphs: u32, unicode: u32, unicode_count: u32, raster: u32, raster_count: u32 }
    Glyph { advance: u16, x_min: i16, y_min: i16, x_max: i16, y_max: i16, path: u16 }
    CmapRun { first: u32, len_minus_one: u16, gid: u16 }
    MathValue { gid: u16, value: i16 }
    Script { gid: u16, script: u16, scriptscript: u16 }
    Construction { gid: u16, variants: u16, variant_count: u16, parts: u16, part_count: u16, has_assembly: u16, correction: i16 }
    Variant { gid: u16, advance: u16 }
    Part { gid: u16, start: u16, end: u16, advance: u16, flags: u16 }
}
