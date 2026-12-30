//! The name of each property Snout can read here. On Windows the system is the one that names them.

use crate::fold::cmp_names;
use crate::text::{BOTH, Text};

/// In Portuguese and English, with the names Windows uses where they are clear on their own.
const LABELS: [(&str, [&str; 2]); 40] = [
    ("System.Title", ["Título", "Title"]),
    ("System.Subject", ["Assunto", "Subject"]),
    ("System.Author", ["Autores", "Authors"]),
    ("System.Keywords", ["Marcas", "Tags"]),
    ("System.Comment", ["Comentários", "Comments"]),
    ("System.Category", ["Categorias", "Categories"]),
    ("System.Company", ["Empresa", "Company"]),
    ("System.Copyright", ["Direitos autorais", "Copyright"]),
    ("System.SimpleRating", ["Classificação", "Rating"]),
    ("System.Document.PageCount", ["Páginas", "Pages"]),
    (
        "System.Document.WordCount",
        ["Contagem de palavras", "Word count"],
    ),
    ("System.Document.SlideCount", ["Slides", "Slides"]),
    ("System.Image.HorizontalSize", ["Largura", "Width"]),
    ("System.Image.VerticalSize", ["Altura", "Height"]),
    (
        "System.Image.BitDepth",
        ["Intensidade de bits", "Bit depth"],
    ),
    (
        "System.Video.FrameWidth",
        ["Largura do quadro", "Frame width"],
    ),
    (
        "System.Video.FrameHeight",
        ["Altura do quadro", "Frame height"],
    ),
    ("System.Video.FrameRate", ["Taxa de quadros", "Frame rate"]),
    (
        "System.Video.TotalBitrate",
        ["Taxa de bits total", "Total bit rate"],
    ),
    ("System.Video.Director", ["Diretores", "Directors"]),
    ("System.Audio.EncodingBitrate", ["Taxa de bits", "Bit rate"]),
    (
        "System.Audio.SampleRate",
        ["Taxa de amostragem de áudio", "Audio sample rate"],
    ),
    ("System.Audio.ChannelCount", ["Canais", "Channels"]),
    ("System.Media.Duration", ["Duração", "Length"]),
    ("System.Media.Year", ["Ano", "Year"]),
    (
        "System.Music.Artist",
        ["Artistas participantes", "Contributing artists"],
    ),
    (
        "System.Music.AlbumArtist",
        ["Artista do álbum", "Album artist"],
    ),
    ("System.Music.AlbumTitle", ["Álbum", "Album"]),
    ("System.Music.Composer", ["Compositores", "Composers"]),
    ("System.Music.Genre", ["Gênero", "Genre"]),
    (
        "System.Music.TrackNumber",
        ["Número da faixa", "Track number"],
    ),
    (
        "System.Photo.CameraManufacturer",
        ["Fabricante da câmera", "Camera maker"],
    ),
    (
        "System.Photo.CameraModel",
        ["Modelo da câmera", "Camera model"],
    ),
    ("System.Photo.LensModel", ["Modelo da lente", "Lens model"]),
    ("System.Photo.Orientation", ["Orientação", "Orientation"]),
    ("System.Photo.DateTaken", ["Data da foto", "Date taken"]),
    (
        "System.Photo.ExposureTime",
        ["Tempo de exposição", "Exposure time"],
    ),
    ("System.Photo.FNumber", ["Número f", "F-stop"]),
    ("System.Photo.ISOSpeed", ["Velocidade ISO", "ISO speed"]),
    (
        "System.Photo.FocalLength",
        ["Distância focal", "Focal length"],
    ),
];

/// The property and its name, ordered by name.
pub fn all(t: &Text) -> Vec<(String, String)> {
    let at = usize::from(!std::ptr::eq(t, BOTH[0]));
    let named = LABELS.iter();
    let mut out: Vec<(String, String)> = named
        .map(|(field, labels)| ((*field).to_owned(), labels[at].to_owned()))
        .collect();
    out.sort_by(|a, b| cmp_names(a.1.as_bytes(), b.1.as_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::ALL;

    /// One that the reader learns and that is missing here would have no way to become a column.
    #[test]
    fn everything_it_can_read_has_a_name() {
        for t in BOTH {
            let all = all(t);
            for field in ALL {
                assert!(all.iter().any(|(known, _)| known == field), "{field}");
            }
            let mut labels: Vec<_> = all.iter().map(|(_, label)| label).collect();
            labels.sort();
            labels.dedup();
            assert_eq!(labels.len(), ALL.len());
        }
        assert_eq!(all(BOTH[0])[0].1, "Álbum");
        assert_eq!(all(BOTH[1])[0].1, "Album");
    }
}
