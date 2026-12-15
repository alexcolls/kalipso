//! Helpers the unit tests share, compiled into kalipso-cli's tests as `crate::test_support`.

use std::path::{Path, PathBuf};
use std::sync::Once;
use std::{env, fs, process};

/// This test run's own folder in the temp folder, removed when the run ends, pass or fail.
fn root() -> PathBuf {
    env::temp_dir().join(format!("kalipso-tests-{}", process::id()))
}

/// A fresh, empty folder for one test, by its canonical path, as kalipso-cli resolves its
/// project's. Names must differ between tests, as they run at the same time.
pub fn dir(name: &str) -> PathBuf {
    static CLEANUP: Once = Once::new();
    CLEANUP.call_once(|| {
        extern "C" fn remove_root() {
            let _ = fs::remove_dir_all(root());
        }
        // The test harness ends with exit(), which runs this.
        unsafe { libc::atexit(remove_root) };
    });
    let dir = root().join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// A PDF of two pages: a wide one, and one turned a quarter. With no cross-reference table,
/// which poppler rebuilds.
pub fn two_page_pdf(path: &Path) {
    fs::write(
        path,
        "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
         2 0 obj<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2>>endobj\n\
         3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>>endobj\n\
         4 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Rotate 90>>endobj\n\
         trailer<</Root 1 0 R>>\n%%EOF\n",
    )
    .unwrap();
}
