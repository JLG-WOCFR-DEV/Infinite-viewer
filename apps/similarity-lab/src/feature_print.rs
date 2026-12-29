//! Vision's `VNGenerateImageFeaturePrintRequest`, revision 2 (macOS 14).

#![allow(
    unsafe_code,
    reason = "Vision is an Objective-C framework without a binding in the workspace: this module is the only caller, \
              sends messages with the signatures of the SDK headers, and hands CoreGraphics a buffer that outlives \
              the bitmap context"
)]

use std::ffi::c_void;

use image::RgbImage;
use objc2::msg_send;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, NSObject};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGImage, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError};

use crate::{LabError, Result};

/// `VNGenerateImageFeaturePrintRequestRevision2`.
pub const REVISION: usize = 2;
/// `kCGImageAlphaNoneSkipLast`.
const SKIP_LAST: u32 = 5;
/// `VNElementTypeFloat`.
const FLOAT: usize = 1;

#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {}

/// The feature print of an sRGB picture, with Vision's default framing (the whole picture, stretched to a square).
///
/// # Errors
///
/// Vision's own error, or an answer that is not a vector of floats.
pub fn feature_print(picture: &RgbImage) -> Result<Vec<f32>> {
    autoreleasepool(|_| {
        let image = cg_image(picture)?;
        let observation = observe(&image)?;
        // SAFETY: `elementType` and `elementCount` are NSUInteger properties and `data` an NSData one, of
        // `VNFeaturePrintObservation`.
        let (kind, count, data): (usize, usize, Retained<NSData>) = unsafe {
            (
                msg_send![&*observation, elementType],
                msg_send![&*observation, elementCount],
                msg_send![&*observation, data],
            )
        };
        let values: Vec<f32> = data
            .to_vec()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_ne_bytes(*bytes))
            .collect();
        if kind != FLOAT || values.len() != count || count == 0 {
            return Err(LabError::Vision(format!(
                "unexpected print: type {kind}, {count} elements"
            )));
        }
        Ok(values)
    })
}

fn cg_image(picture: &RgbImage) -> Result<CFRetained<CGImage>> {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let mut rgbx: Vec<u8> = picture.pixels().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    // SAFETY: the constant is a CFString CoreGraphics owns for the life of the process.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
    // SAFETY: the buffer holds `height` rows of `width * 4` bytes and outlives the context, dropped in this
    // function; the image is a copy.
    let context = unsafe {
        CGBitmapContextCreate(
            rgbx.as_mut_ptr().cast::<c_void>(),
            width,
            height,
            8,
            width * 4,
            space.as_deref(),
            SKIP_LAST,
        )
    };
    let image = CGBitmapContextCreateImage(context.as_deref());
    drop(context);
    drop(rgbx);
    image.ok_or_else(|| LabError::Vision("CoreGraphics refused the picture".to_owned()))
}

fn class(name: &std::ffi::CStr) -> Result<&'static AnyClass> {
    AnyClass::get(name).ok_or_else(|| LabError::Vision(format!("{} is missing", name.to_string_lossy())))
}

fn observe(image: &CGImage) -> Result<Retained<NSObject>> {
    let request_class = class(c"VNGenerateImageFeaturePrintRequest")?;
    let handler_class = class(c"VNImageRequestHandler")?;
    let options = NSDictionary::<AnyObject, AnyObject>::new();
    // SAFETY: the messages and their types are those of VNRequest.h, VNRequestHandler.h and
    // VNGenerateImageFeaturePrintRequest.h; `new` and `init…` return owned objects, the results are an
    // NSArray of observations.
    unsafe {
        let request: Retained<NSObject> = msg_send![request_class, new];
        let () = msg_send![&*request, setRevision: REVISION];
        let handler: Allocated<NSObject> = msg_send![handler_class, alloc];
        let handler: Retained<NSObject> = msg_send![handler, initWithCGImage: image, options: &*options];
        let requests = NSArray::from_slice(&[&*request]);
        let done: std::result::Result<(), Retained<NSError>> =
            msg_send![&*handler, performRequests: &*requests, error: _];
        done.map_err(|error| LabError::Vision(error.localizedDescription().to_string()))?;
        let results: Option<Retained<NSArray<NSObject>>> = msg_send![&*request, results];
        results
            .and_then(|results| results.firstObject())
            .ok_or_else(|| LabError::Vision("no observation".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2_foundation::NSError;

    use super::{cg_image, feature_print, observe};
    use crate::{LabError, Result};

    fn scene(shift: u32) -> RgbImage {
        RgbImage::from_fn(320, 240, |x, y| {
            let inside = (x + shift).abs_diff(160).pow(2) + y.abs_diff(120).pow(2) < 3600;
            if inside {
                Rgb([220, 60, 40])
            } else {
                Rgb([40, u8::try_from(y / 2).unwrap_or(0), 160])
            }
        })
    }

    /// The bench compares prints itself; its distance must be the one Vision defines.
    #[test]
    fn our_distance_is_visions() -> Result<()> {
        let (a, b) = (scene(0), scene(70));
        let (left, right) = (observe(&*cg_image(&a)?)?, observe(&*cg_image(&b)?)?);
        let mut theirs = 0.0f32;
        // SAFETY: the signature of `computeDistance:toFeaturePrintObservation:error:` in VNObservation.h.
        let done: std::result::Result<(), Retained<NSError>> = unsafe {
            msg_send![&*left, computeDistance: &mut theirs, toFeaturePrintObservation: &*right, error: _]
        };
        done.map_err(|error| LabError::Vision(error.localizedDescription().to_string()))?;
        let (a, b) = (feature_print(&a)?, feature_print(&b)?);
        let ours = a
            .iter()
            .zip(&b)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
            .sqrt();
        assert!(
            theirs > 0.0 && (ours - theirs).abs() < 1e-3,
            "ours {ours}, theirs {theirs}, {} floats",
            a.len()
        );
        Ok(())
    }
}
