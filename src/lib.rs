//! When calling from C, the general ordering is:
//! 1. whatever preferences the AT needs to set, it is done with calls to [`SetPreference`].
//! 2. the MathML is sent over via [`SetMathML`].
//! 3. AT calls to get the speech [`GetSpokenText`] and calls [`GetBraille`] to get the (Unicode) braille.
//! 
//! It is also possible to find out the current value of a preference by calling [`GetPreference`]
//! 
//! Navigation can be done via calls to either:
//! * [`DoNavigateKeyPress`] (takes key events as input)
//! * [`DoNavigateCommand`] (takes the commands the key events internally map to)
//!
//! Both return a string to speak.
//! To highlight the node on is on, 'id's are used. If they weren't already present,
//! [`SetMathML`] returns a string representing MathML that contains 'id's for any node that doesn't already
//! have an 'id' set.
//!
//! You can get the current node with:
//! [GetNavigationLocation] which returns a [NavigationLocation] structure containing the `id` and the `offset`.
//! The node can be set with [SetNavigationLocation].
//!
//! To highlight the current node, call [GetNavigationHighlightIds]. It returns a [NavigationHighlight] structure
//! containing the `id`s of the elements to highlight and the `character` to highlight in them.
//!
//! The MathML associated with the current navigation Location (the entire node, not the part referenced by an `offset`) can be retrieved with:
//! * [`GetNavigationMathML`] -- returns a string representing the MathML for the selected node
//!
//! The braille routing cursor can be used to set the navigation node associated with the braille displayed at that location (0-base) by calling:
//! [GetNavigationLocationFromBraillePosition].
//! Like [GetNavigationLocation] which returns a [NavigationLocation] structure containing the `id` and the `offset`.
//!
//! AT can pass key strokes to allow a user to navigate the MathML by calling [`DoNavigateKeyPress`]; the speech is returned.
//! To get the MathML associated with the current navigation node, call [`GetNavigationMathML`].
//!
//! Internally, Rust returns a Result<> type. I don't know how to express this in the interface (maybe it is possible via enums?).
//! Instead, most functions return a string. When the string is empty, that indicates an error.
//! For functions that one doesn't normally expect a string (e.g, [`SetRulesDir`]), "Ok" is returned for consistency.
//! For errors, call [`GetError`]: it returns a string representing the error.
//! 
//! IMPORTANT: Rust allocates all the strings and its allocator and C's allocator and not compatible.
//!   EVERY string returned from Rust (including errors/empty strings) must be deallocated by calling FreeMathCATString().
//! Failure to call FreeMathCATString() will result in a memory leak.

#![allow(non_snake_case)]
#![allow(clippy::needless_return)]

use libmathcat::*;
use std::cell::RefCell;
use std::ffi::{CString, CStr};
use std::os::raw::c_char;

thread_local!{
    /// The current node being navigated (also spoken and brailled) is stored in `MATHML_INSTANCE`.
    pub static ERROR_STRING: RefCell<String> = RefCell::new(String::default());
}

fn change_error_string_value(new_string: String) {
    ERROR_STRING.with(|string: &RefCell<String>| {
        let mut string = string.borrow_mut();
        string.clear();
        string.push_str(&new_string);
    })
}

#[unsafe(no_mangle)]
/// Returns the error set by the last call.
/// Calling GetError() will clear the current error.
/// If there is no error, "" (an empty string) will be returned.
pub extern "C" fn GetError() -> *const c_char {
    ERROR_STRING.with(|string: &RefCell<String>| {
        let mut string = string.borrow_mut();
        let result = to_c_string(string.as_bytes());
        string.clear();
        return result;
    })
}



/// The C string for `string`; the caller must free it with `FreeMathCATString`.
/// A C string can't contain a null character, but "&#0;" in the MathML puts one in the result, so any are removed.
/// This must not panic: a panic in an `extern "C"` function can't be caught, so it ends the program that called MathCAT.
fn to_c_string(string: impl Into<Vec<u8>>) -> *mut c_char {
    let mut bytes = string.into();
    bytes.retain(|&byte| byte != 0);
    return CString::new(bytes).unwrap_or_default().into_raw();
}

/// The Rust string for `cstr`. A null pointer is treated as an empty string: reading it would crash the program that called MathCAT.
fn safe_string(cstr: *const c_char) -> String {
    if cstr.is_null() {
        return String::new();
    }
    return unsafe {
        CStr::from_ptr(cstr).to_string_lossy().into_owned()
    }
}

/// The error type returned from MathCAT is from an error package, so we can't implement From on it.
/// Instead, we write a wrapper function that deals with the error conversion
fn set_string_error(result: Result<String, libmathcat::errors::Error>) -> *const c_char {
    return match result {
        Ok(answer) => to_c_string(answer),
        Err(e) => {
            change_error_string_value(errors_to_string(&e));
            to_c_string("")
        },
    };
}

fn set_int_error(result: Result<usize, libmathcat::errors::Error>) -> u32 {
    return match result {
        Ok(answer) => answer as u32,
        Err(e) => {
            change_error_string_value(errors_to_string(&e));
            0
        },
    };
}

fn set_empty_error(result: Result<(), libmathcat::errors::Error>) -> *const c_char {
    return match result {
        Ok(_) => to_c_string("Ok"),
        Err(e) => {
            change_error_string_value(errors_to_string(&e));
            to_c_string("")
        },
    };
}

#[unsafe(no_mangle)]
/// IMPORTANT: For every MathCAT function that returns a string, it must be free'd with this call
/// If this is not called, the memory will be leaked.
///
/// # Safety
/// `str` must be either null or a pointer previously returned by a MathCAT function that allocates a string.
/// It must not be freed more than once.
pub unsafe extern "C" fn FreeMathCATString(str: *mut c_char) {
    unsafe {
        if !str.is_null() {
            drop(CString::from_raw(str));
        };
    }
}

#[unsafe(no_mangle)]
/// The absolute path location of the MathCAT Rules dir.
/// Returns "Ok" or an empty string if there is an error (use GetError()).
/// IMPORTANT: This should be the first call to MathCAT
pub extern "C" fn SetRulesDir(rules_dir_location: *const c_char) -> *const c_char {
    return set_empty_error(
        set_rules_dir(safe_string(rules_dir_location))
    );
}

#[unsafe(no_mangle)]
/// The MathML to be spoken, brailled, or navigated.
///
/// This will override any previous MathML that was set.
/// Returns: the MathML that was set, annotated with 'id' values on each node (if none were present)
/// The 'id' values can be used during navigation for highlighting the current node
pub extern "C" fn SetMathML(mathml_str: *const c_char) -> *const c_char {
    return set_string_error(
        set_mathml(safe_string(mathml_str))
    );
}

#[unsafe(no_mangle)]
/// Get the spoken text of the MathML that was set.
/// The speech takes into account any AT or user preferences.
pub extern "C" fn GetMathCATVersion() -> *const c_char {    
    return set_string_error( Ok(get_version()) );
}

#[unsafe(no_mangle)]
/// Get the spoken text of the MathML that was set.
/// The speech takes into account any AT or user preferences.
pub extern "C" fn GetSpokenText() -> *const c_char {
    return set_string_error( get_spoken_text() );
}

#[unsafe(no_mangle)]
/// Set an API preference. The preference name should be a known preference name.
/// The value should either be a string or a number (depending upon the preference being set)
///
/// This function can be called multiple times to set different values.
/// The values are persistent but can be overwritten by setting a preference with the same name and a different value.
pub extern "C" fn SetPreference(name: *const c_char, value: *const c_char) -> *const c_char {
    let name = safe_string(name);
    let value = safe_string(value);
    return set_empty_error( set_preference(name, value) );
}

#[unsafe(no_mangle)]
/// Set an API preference. The preference name should be a known preference name.
/// The value should either be a string or a number (depending upon the preference being set)
///
/// This function can be called multiple times to set different values.
/// The values are persistent but can be overwritten by setting a preference with the same name and a different value.
pub extern "C" fn GetPreference(name: *const c_char) -> *const c_char {
    return match get_preference( safe_string(name) ) {
        Ok(value) => {
            set_string_error( Ok(value))
        },
        Err(_) => {
            change_error_string_value( format!("Unknown preference name {}", safe_string(name)) );
            set_string_error( Ok( String::default() ) )
        },
    };
}

#[unsafe(no_mangle)]
/// Get the braille associated with the MathML that was set by [`set_mathml`].
/// The braille returned depends upon the preference for the `code` preference (default `Nemeth`).
/// 
/// If 'nav_node_id' is a non-empty string, the node is highlighted based on the value of `BrailleNavHighlight` (default: `EndPoints`)
pub extern "C" fn GetBraille(nav_node_id: *const c_char) -> *const c_char {
    return set_string_error( get_braille(safe_string(nav_node_id)) );
}

#[unsafe(no_mangle)]
/// Get the braille associated with the current navigation focus of the MathML that was set by [`set_mathml`].
/// The braille returned depends upon the preference for the `code` preference (default `Nemeth`).
/// 
/// The returned braille is brailled as if the current navigation focus is the entire expression to be brailled.
pub extern "C" fn GetNavigationBraille() -> *const c_char {
    return set_string_error( get_navigation_braille() );
}

#[unsafe(no_mangle)]
/// Given a key code along with the modifier keys, the current node is moved accordingly (or value reported in some cases).
///
/// The spoken text for the new current node is returned.
pub extern "C" fn DoNavigateKeyPress(key: usize, shift_key: bool, control_key: bool, alt_key: bool, meta_key: bool) -> *const c_char {
    return set_string_error( do_navigate_keypress(key, shift_key, control_key, alt_key, meta_key) );
}

#[unsafe(no_mangle)]
/// Given a command, the current node is moved accordingly (or value reported in some cases).
///
/// The spoken text for the new current node is returned.
/// 
/// The list of legal commands are:
/// "MovePrevious", "MoveNext", "MoveStart", "MoveEnd", "MoveLineStart", "MoveLineEnd", 
/// "MoveCellPrevious", "MoveCellNext", "MoveCellUp", "MoveCellDown", "MoveColumnStart", "MoveColumnEnd", 
/// "ZoomIn", "ZoomOut", "ZoomOutAll", "ZoomInAll", 
/// "MoveLastLocation", 
/// "ReadPrevious", "ReadNext", "ReadCurrent", "ReadCellCurrent", "ReadStart", "ReadEnd", "ReadLineStart", "ReadLineEnd", 
/// "DescribePrevious", "DescribeNext", "DescribeCurrent", 
/// "WhereAmI", "WhereAmIAll", 
/// "ToggleZoomLockUp", "ToggleZoomLockDown", "ToggleSpeakMode", 
/// "Exit", 
/// "MoveTo0","MoveTo1","MoveTo2","MoveTo3","MoveTo4","MoveTo5","MoveTo6","MoveTo7","MoveTo8","MoveTo9",
/// "Read0","Read1","Read2","Read3","Read4","Read5","Read6","Read7","Read8","Read9",
/// "Describe0","Describe1","Describe2","Describe3","Describe4","Describe5","Describe6","Describe7","Describe8","Describe9",
/// "SetPlacemarker0","SetPlacemarker1","SetPlacemarker2","SetPlacemarker3","SetPlacemarker4","SetPlacemarker5","SetPlacemarker6","SetPlacemarker7","SetPlacemarker8","SetPlacemarker9",
pub extern "C" fn DoNavigateCommand(command: *const c_char) -> *const c_char {
    return set_string_error( do_navigate_command(safe_string(command)) );
}

#[unsafe(no_mangle)]
/// Return the MathML associated with the current (navigation) node.
pub extern "C" fn GetNavigationMathML() -> *const c_char {
    return match get_navigation_mathml() {
        Err(e) => set_string_error(Err(e)),
        Ok((nav_mathml, _)) => set_string_error( Ok(nav_mathml) ),
    }
}


#[unsafe(no_mangle)]
/// Return the id of the MathML associated with the current (navigation) node.
/// Note: this is deprecated -- use GetNavigationLocation()
pub extern "C" fn GetNavigationMathMLId() -> *const c_char {
    return match get_navigation_mathml_id() {
        Err(e) => set_string_error(Err(e)),
        Ok((nav_id, _)) => set_string_error( Ok(nav_id) ),
    }
}
/// Return the id of the MathML associated with the current (navigation) node.
/// Note: this is deprecated -- use GetNavigationLocation()
pub extern "C" fn GetNavigationMathMLIdOffset() -> u32 {
    return match get_navigation_mathml_id() {
        Err(e) => set_int_error(Err(e)),
        Ok((_, nav_offset)) => set_int_error( Ok(nav_offset) ),
    }
}

#[unsafe(no_mangle)]
/// Return the offset from the MathML node associated with the current (navigation) node.
/// Note: this is deprecated -- use GetNavigationLocation()
pub extern "C" fn GetNavigationMathMLOffset() -> u32 {
    return match get_navigation_mathml() {
        Err(e) => set_int_error(Err(e)),
        Ok((_, nav_offset)) => set_int_error( Ok(nav_offset) ),
    }
}

#[repr(C)]
/// `NavigationLocation` is a structure used with Navigation.
/// In many cases, the `id` is enough to uniquely identify the navigation location.
/// However, for a number such as "123" or an identifier such as "sin", there is no `id` representing each character.
/// An `offset` is used to uniquely identify each character. `offset` = 0 is the entire identifier, 1 is the first char, etc.
/// For example, the "i" in `<mi id='xyz-123'>sin</mi>` has `id="xyz-123"` and `offset=1`.
///
/// Navigation can also be on a node that intent made, one that is not in the MathML (e.g., `v₀` in `v₀²`).
/// It has the `id` of the MathML element it came from, and the `offset` (1, 2, ...) tells it apart from that element.
/// To find what to highlight, use [GetNavigationHighlightIds].
pub struct NavigationLocation {
    id: *const c_char,
    offset: u32,
}

#[unsafe(no_mangle)]
/// Set the location of the navigation node associated with the current MathML expression.
/// Returns "Ok" or an empty string if there is an error (use GetError()).
pub extern "C" fn SetNavigationLocation(location: NavigationLocation) -> *const c_char {
    return set_empty_error(
        set_navigation_node(safe_string(location.id), location.offset as usize)
    )
}

#[unsafe(no_mangle)]
/// Return the NavigationLocation (id and offset) associated with the current (navigation) node.
/// If there is an error, the id is set to an empty string (use GetError()).
pub extern "C" fn GetNavigationLocation() -> NavigationLocation {
    return match get_navigation_mathml_id() {
        Err(e) => {
            change_error_string_value(errors_to_string(&e));
            NavigationLocation {
                id: to_c_string(""),
                offset: 0_u32,
            }
        },
        Ok((nav_id, nav_offset)) => {
            NavigationLocation {
                id: to_c_string(nav_id),
                offset: nav_offset as u32,
            }
        },
    }
}

#[unsafe(no_mangle)]
/// Return the NavigationLocation (id and offset) associated with braille cursor location (0-based).
/// If there is an error, the id is set to an empty string (use GetError()).
pub extern "C" fn GetNavigationLocationFromBraillePosition(position: u32) -> NavigationLocation {
    return match get_navigation_node_from_braille_position(position as usize) {
        Err(e) => {
            change_error_string_value(errors_to_string(&e));
            NavigationLocation {
                id: to_c_string(""),
                offset: 0_u32,
            }
        },
        Ok((nav_id, nav_offset)) => {
            NavigationLocation {
                id: to_c_string(nav_id),
                offset: nav_offset as u32,
            }
        },
    }
}

#[repr(C)]
pub struct CStringArray {
    pub data: *mut *mut c_char,
    pub len: usize,
}

#[repr(C)]
/// `NavigationHighlight` is what [GetNavigationHighlightIds] returns: the `id`s of the MathML elements to highlight,
/// and the `character` to highlight (starting at 1) when there is one `id` and it is a leaf (0 means all of the elements).
/// Call FreeMathCATStringArray() on `ids` when you are done with it.
pub struct NavigationHighlight {
    pub ids: CStringArray,
    pub character: u32,
}

#[unsafe(no_mangle)]
/// Return the ids of the MathML elements to highlight for the current (navigation) node, and the character to highlight.
/// A node that intent made (e.g., `v₀` in `v₀²`) is not displayed: the MathML elements in it are returned (`v` and `0`),
/// in document order. If there are none (e.g., a literal in an intent), the id of the element it came from is returned.
/// Unless intent made the navigation node, this is the same as [GetNavigationLocation] with the id in a list.
/// If there is an error, `ids` is empty (use GetError()).
pub extern "C" fn GetNavigationHighlightIds() -> NavigationHighlight {
    return match get_navigation_highlight_ids() {
        Ok((ids, character)) => NavigationHighlight { ids: vec_to_cstring_array(ids), character: character as u32 },
        Err(e) => {
            change_error_string_value(errors_to_string(&e));
            NavigationHighlight { ids: CStringArray { data: std::ptr::null_mut(), len: 0 }, character: 0 }
        }
    };
}

#[unsafe(no_mangle)]
/// Call this when you are done with the CStringArray returned by a function.
/// It is safe to call with the empty array (`data` is NULL) that a function returns when there is an error.
pub extern "C" fn FreeMathCATStringArray(array: CStringArray) {
    if array.data.is_null() {
        return;     // an error: nothing was allocated
    }
    unsafe {
        // `vec_to_cstring_array` made `data` from a boxed slice of `len` strings
        let strings = Box::from_raw(std::ptr::slice_from_raw_parts_mut(array.data, array.len));
        for &string in strings.iter() {
            drop(CString::from_raw(string));
        }
    }
}

#[unsafe(no_mangle)]
/// Return the braille codes that are supported in this version of MathCAT.
/// If there is an error, the array is empty (`data` is NULL; use GetError()).
pub extern "C" fn GetSupportedBrailleCodes() -> CStringArray {
    match libmathcat::get_supported_braille_codes() {
        Ok(codes) => vec_to_cstring_array(codes),
        Err(e) => {
            change_error_string_value(errors_to_string(&e));
            CStringArray { data: std::ptr::null_mut(), len: 0 }
        }
    }
}

#[unsafe(no_mangle)]
/// Return the languages that are supported in this version of MathCAT.
/// If there is an error, the array is empty (`data` is NULL; use GetError()).
pub extern "C" fn GetSupportedLanguages() -> CStringArray {
    match libmathcat::get_supported_languages() {
        Ok(languages) => vec_to_cstring_array(languages),
        Err(e) => {
            change_error_string_value(errors_to_string(&e));
            CStringArray { data: std::ptr::null_mut(), len: 0 }
        }
    }
}

#[unsafe(no_mangle)]
/// Return the speech styles that are supported for `language` in this version of MathCAT.
/// If there is an error, the array is empty (`data` is NULL; use GetError()).
pub extern "C" fn GetSupportedSpeechStyles(language: *const c_char) -> CStringArray {
    match libmathcat::get_supported_speech_styles(safe_string(language)) {
        Ok(styles) => vec_to_cstring_array(styles),
        Err(e) => {
            change_error_string_value(errors_to_string(&e));
            CStringArray { data: std::ptr::null_mut(), len: 0 }
        }
    }
}

/// The strings in `vec` as an array for C. `FreeMathCATStringArray` frees it.
/// A boxed slice is used (not a `Vec`) so its capacity is exactly `len`, which is all that `FreeMathCATStringArray` knows.
fn vec_to_cstring_array(vec: Vec<String>) -> CStringArray {
    let c_strings: Box<[*mut c_char]> = vec.iter()
        .map(|s| to_c_string(s.as_bytes()))
        .collect();
    let len = c_strings.len();
    let data = Box::into_raw(c_strings) as *mut *mut c_char;   // FreeMathCATStringArray frees it
    return CStringArray { data, len };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_characters_are_removed() {
        for (string, expected) in [("", ""), ("abc", "abc"), ("\0", ""), ("a\0b\0", "ab")] {
            let c_string = to_c_string(string);
            assert_eq!(safe_string(c_string), expected);
            unsafe { FreeMathCATString(c_string) };
        }
    }

    /// A null pointer is the same as an empty string for every function that is given a string
    #[test]
    fn null_pointers_are_empty_strings() {
        let null = std::ptr::null();
        let check = |result: *const c_char, expected: &str| {
            assert_eq!(safe_string(result), expected);
            unsafe { FreeMathCATString(result as *mut c_char) };
        };

        assert_eq!(safe_string(null), "");
        check(SetMathML(null), "");
        check(SetPreference(null, null), "");
        check(SetPreference(c"Verbosity".as_ptr(), null), "Ok");
        check(GetPreference(null), "");
        check(GetBraille(null), "");
        check(DoNavigateCommand(null), "");
        check(SetNavigationLocation(NavigationLocation { id: null, offset: 0 }), "");
        FreeMathCATStringArray(GetSupportedSpeechStyles(null));
        assert!(!SetRulesDir(null).is_null());      // the result depends on the environment variable MathCATRulesDir
    }

    #[test]
    fn error_with_null_character() {
        change_error_string_value("bad\0 input".to_string());
        let error = GetError();
        assert_eq!(safe_string(error), "bad input");
        unsafe { FreeMathCATString(error as *mut c_char) };
    }
}
