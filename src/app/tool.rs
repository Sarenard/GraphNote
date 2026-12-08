use crate::board::items::NoteKind;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Select,
    Text,
    Latex,
    Pen,
    Eraser,
    Bucket,
    Arrow,
    Link,
    Ocr,
}

impl Tool {
    pub(super) fn hint(self) -> &'static str {
        match self {
            Self::Select => "Glissez pour sélectionner ou déplacer · Tapez pour écrire",
            Self::Latex => "Cliquez sur le tableau pour ajouter une formule",
            Self::Arrow => "Glissez du départ vers la pointe de la flèche",
            Self::Pen => "Glissez pour dessiner · Maj pour tracer une droite",
            Self::Eraser => "Glissez sur les objets à gommer",
            Self::Bucket => "Cliquez dans un contour fermé pour le remplir",
            Self::Text => "Cliquez sur le tableau pour écrire",
            Self::Link => "Cliquez pour créer ou modifier un lien",
            Self::Ocr => "Encadrez le texte à reconnaître",
        }
    }

    pub(super) fn note_kind(self) -> Option<NoteKind> {
        match self {
            Self::Select
            | Self::Pen
            | Self::Eraser
            | Self::Bucket
            | Self::Arrow
            | Self::Link
            | Self::Ocr => None,
            Self::Text => Some(NoteKind::Text),
            Self::Latex => Some(NoteKind::Latex),
        }
    }
}
