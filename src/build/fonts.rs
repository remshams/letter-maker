//! The fonts of the PDF and of text in drawings. They are part of the program.
pub static FONTS: [&[u8]; 8] = [
    include_bytes!("../../fonts/Gelasio-Regular.ttf"),
    include_bytes!("../../fonts/Gelasio-Bold.ttf"),
    include_bytes!("../../fonts/Gelasio-Italic.ttf"),
    include_bytes!("../../fonts/Gelasio-BoldItalic.ttf"),
    include_bytes!("../../fonts/Arimo-Regular.ttf"),
    include_bytes!("../../fonts/Arimo-Bold.ttf"),
    include_bytes!("../../fonts/Arimo-Italic.ttf"),
    include_bytes!("../../fonts/Arimo-BoldItalic.ttf"),
];
