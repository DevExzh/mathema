//! Compile the thirteen physical Mathema faces into a shared, little-endian data set.
use proc_macro2::{Literal, TokenStream};
use quote::quote;
use std::{collections::BTreeSet, fs, path::Path};
use syn::{
    Ident, LitStr, Token, parenthesized,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

mod cmap;
mod extract;
mod math;
mod outline;
mod pack;
mod records;
#[cfg(test)]
mod tests;

const IDS: [&str; 13] = [
    "Math",
    "RomanRegular",
    "RomanBold",
    "RomanItalic",
    "RomanBoldItalic",
    "SansRegular",
    "SansBold",
    "SansItalic",
    "SansBoldItalic",
    "MonoRegular",
    "MonoItalic",
    "MonoBold",
    "MonoBoldItalic",
];

struct Input {
    id: Ident,
    role: Ident,
    path: LitStr,
}

impl Parse for Input {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let id = input.parse()?;
        input.parse::<Token![=>]>()?;
        let role = input.parse()?;
        let args;
        parenthesized!(args in input);
        let path = args.parse()?;
        if !args.is_empty() {
            return Err(args.error("expected one source path"));
        }
        Ok(Self { id, role, path })
    }
}

fn expand(inputs: Punctuated<Input, Token![,]>, root: &Path) -> syn::Result<TokenStream> {
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut sources = Vec::new();
    for input in inputs {
        let id = IDS
            .iter()
            .position(|&name| input.id == name)
            .ok_or_else(|| syn::Error::new(input.id.span(), "unknown Mathema face ID"))?;
        let role = if id == 0 { "math" } else { "text" };
        let name = input.path.value();
        let error = |why: &str| {
            syn::Error::new(
                input.path.span(),
                format!("{} ({role}) {name}: {why}", input.id),
            )
        };
        if input.role != role {
            return Err(error("wrong face role"));
        }
        if !ids.insert(id) {
            return Err(error("duplicate face ID"));
        }
        if name.is_empty() || Path::new(&name).is_absolute() || !names.insert(name.clone()) {
            return Err(error("expected a distinct relative source path"));
        }
        sources.push((name, id, input.path));
    }
    if ids.len() != IDS.len() {
        let missing: Vec<_> = IDS
            .iter()
            .enumerate()
            .filter(|(i, _)| !ids.contains(i))
            .map(|(_, s)| *s)
            .collect();
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            format!("missing faces: {}", missing.join(", ")),
        ));
    }
    // First occurrence assigns a pool ID. Source order is independent of the invocation.
    sources.sort_by(|a, b| a.0.cmp(&b.0));
    let mut family = pack::Family::default();
    let mut tracking = Vec::new();
    for (name, id, path) in sources {
        let error = |msg: String| {
            syn::Error::new(
                path.span(),
                format!(
                    "{} ({}) {name}: {msg}",
                    IDS[id],
                    if id == 0 { "math" } else { "text" }
                ),
            )
        };
        let bytes = fs::read(root.join(&name)).map_err(|e| error(e.to_string()))?;
        extract::face(&mut family, id, &bytes).map_err(error)?;
        tracking.push(path);
    }
    let (data, layout) = family
        .finish()
        .map_err(|e| syn::Error::new(proc_macro2::Span::call_site(), e))?;
    let bytes = Literal::byte_string(&data);
    let readers = records::readers();
    Ok(quote! {
        // rustc expands these inputs for dep-info. Keeping the expressions in
        // an unused function body also keeps the OTFs out of rlib metadata.
        const _: fn() = || {
            #(let _ = ::core::include_bytes!(::core::concat!(::core::env!("CARGO_MANIFEST_DIR"), "/", #tracking));)*
        };
        static MATHEMA_FONT_DATA: &[u8] = #bytes;
        #layout
        #readers
    })
}

/// Include a Mathema font family. Each entry has the form
/// `Math => math("path.otf")` or `RomanRegular => text("path.otf")`.
/// Paths are relative to the invoking package's manifest. The expansion declares
/// the contiguous byte slice `MATHEMA_FONT_DATA`, its record readers and named layout.
#[proc_macro]
pub fn include_fonts(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let inputs =
        syn::parse_macro_input!(input with Punctuated::<Input,Token![,]>::parse_terminated);
    let Some(root) = std::env::var_os("CARGO_MANIFEST_DIR") else {
        return syn::Error::new(proc_macro2::Span::call_site(), "missing CARGO_MANIFEST_DIR")
            .into_compile_error()
            .into();
    };
    expand(inputs, Path::new(&root))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

type Result<T> = std::result::Result<T, String>;

fn short(n: usize, field: &str) -> Result<u16> {
    u16::try_from(n).map_err(|_| format!("{field} exceeds u16"))
}

fn offset(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_| "Mathema data offset exceeds u32".to_string())
}

fn checked_gid(n: u32, count: u16) -> Result<u16> {
    if n < u32::from(count) {
        Ok(n as u16)
    } else {
        Err(format!("glyph ID {n} outside maxp count {count}"))
    }
}
