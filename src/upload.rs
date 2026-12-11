//Uploads kept under UPLOADS_PATH (served at UPLOADS_URL), named like the PHP actions name them:
//{slug of the original name}-{random}.{ext}. Images are cropped to fill a square, like
//Image::make()->fit(300, 300).

use std::path::{Path, PathBuf};

use laravel::http::UploadedFile;

use crate::config;
use crate::response::fail;

pub const IMAGE_EXTENSIONS: [&str; 5] = ["jpeg", "png", "jpg", "gif", "svg"];

//the checks of the image validators: required, an image, at most 5 MB
pub fn validate_image(file: Option<&UploadedFile>) -> laravel::Result<()> {
    let Some(file) = file else {
        return Err(fail("Image is required"));
    };
    if !IMAGE_EXTENSIONS.contains(&extension(file).as_str()) {
        return Err(fail("Only images are allowed"));
    }
    if file.size() > 5120 * 1024 {
        return Err(fail("Max size was exceeded. 5MB is the limit."));
    }
    Ok(())
}

pub fn extension(file: &UploadedFile) -> String {
    file.extension().map(str::to_lowercase).unwrap_or_default()
}

//the absolute folder for an uploads-relative folder like "/channels/3"
pub fn path(relative: &str) -> PathBuf {
    let root = PathBuf::from(&config().uploads_path);
    let root = if root.is_absolute() { root } else { laravel::config().app.base_path.join(root) };
    root.join(relative.trim_start_matches('/'))
}

//stores the file in an uploads-relative folder and returns its uploads path ("/folder/name.ext")
pub async fn store(file: &UploadedFile, folder: &str, random_length: usize) -> laravel::Result<String> {
    let client_name = file.client_name().to_owned();
    let stem = Path::new(&client_name).file_stem().and_then(|stem| stem.to_str()).unwrap_or("file");
    let extension = extension(file);
    let extension = if extension.is_empty() { "bin".to_owned() } else { extension };
    let name = format!("{}-{}.{}", crate::str::slug(stem), crate::str::random(random_length), extension);

    let folder = format!("/{}", folder.trim_matches('/'));
    let directory = path(&folder);
    tokio_create_dir(&directory).await?;

    let bytes = file.bytes().await?;
    std::fs::write(directory.join(&name), &bytes)?;

    Ok(format!("{folder}/{name}"))
}

async fn tokio_create_dir(directory: &Path) -> laravel::Result<()> {
    std::fs::create_dir_all(directory)?;
    Ok(())
}

//stores an image and crops it to fill a size x size square (svgs are kept as they are)
pub async fn store_image(file: &UploadedFile, folder: &str, random_length: usize, size: u32) -> laravel::Result<String> {
    let relative = store(file, folder, random_length).await?;
    let absolute = path(&relative);

    if extension(file) != "svg" {
        let fitted = image::open(&absolute).map(|image| image.resize_to_fill(size, size, image::imageops::FilterType::Lanczos3));
        if let Ok(fitted) = fitted {
            fitted.save(&absolute).map_err(|error| laravel::Error::msg(format!("the image couldn't be saved: {error}")))?;
        }
    }

    Ok(relative)
}
