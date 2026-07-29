//! Pure projection logic for library search, filters, and Moments grouping.
//!
//! Keeping this module independent from the UI and catalog schema makes live
//! filtering cheap to test and leaves album/camera search as additive terms.

use std::{collections::HashMap, fmt};

use crate::catalog::{PhotoId, PhotoRecord};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StarFilter {
    Starred,
    Unstarred,
}

impl fmt::Display for StarFilter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Starred => "Starred",
            Self::Unstarred => "Unstarred",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoType {
    Jpeg,
    Png,
    WebP,
    Gif,
    Tiff,
}

impl PhotoType {
    pub const ALL: [Self; 5] = [Self::Jpeg, Self::Png, Self::WebP, Self::Gif, Self::Tiff];

    fn matches(self, photo: &PhotoRecord) -> bool {
        let extension = photo
            .path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        match self {
            Self::Jpeg => {
                extension.eq_ignore_ascii_case("jpg") || extension.eq_ignore_ascii_case("jpeg")
            }
            Self::Png => extension.eq_ignore_ascii_case("png"),
            Self::WebP => extension.eq_ignore_ascii_case("webp"),
            Self::Gif => extension.eq_ignore_ascii_case("gif"),
            Self::Tiff => {
                extension.eq_ignore_ascii_case("tif") || extension.eq_ignore_ascii_case("tiff")
            }
        }
    }
}

impl fmt::Display for PhotoType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Jpeg => "JPEG",
            Self::Png => "PNG",
            Self::WebP => "WebP",
            Self::Gif => "GIF",
            Self::Tiff => "TIFF",
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryFilter {
    pub star: Option<StarFilter>,
    pub photo_type: Option<PhotoType>,
}

impl LibraryFilter {
    pub fn is_empty(&self) -> bool {
        self.star.is_none() && self.photo_type.is_none()
    }

    pub fn matches(&self, photo: &PhotoRecord) -> bool {
        let star_matches = match self.star {
            Some(StarFilter::Starred) => photo.curation.starred,
            Some(StarFilter::Unstarred) => !photo.curation.starred,
            None => true,
        };
        star_matches && self.photo_type.is_none_or(|kind| kind.matches(photo))
    }
}

/// Lowercased, searchable text for one photo over stable catalog fields.
///
/// `related_terms` is deliberately supplied by the caller. Album names are
/// passed here without coupling this phase to their schema; the same hook can
/// carry camera/lens text when that metadata exists.
///
/// Blobs are computed once when the catalog snapshot changes and matched with
/// [`blob_matches`] per keystroke, so live search never re-walks or
/// re-allocates per photo.
pub fn search_blob(photo: &PhotoRecord, related_terms: &[&str]) -> String {
    let mut searchable = photo.path.to_string_lossy().to_lowercase();
    if let Some(caption) = &photo.curation.caption {
        searchable.push(' ');
        searchable.push_str(&caption.to_lowercase());
    }
    if photo.width > 0 && photo.height > 0 {
        searchable.push_str(&format!(" {}x{}", photo.width, photo.height));
    }
    searchable.push(' ');
    searchable.push_str(&photo_date(photo).search_text());
    for term in related_terms {
        searchable.push(' ');
        searchable.push_str(&term.to_lowercase());
    }
    searchable
}

/// Case-insensitive token match against a prebuilt [`search_blob`].
pub fn blob_matches(blob: &str, tokens: &[String]) -> bool {
    tokens.iter().all(|token| blob.contains(token.as_str()))
}

/// One-shot convenience over [`search_blob`] + [`blob_matches`].
pub fn matches_search(photo: &PhotoRecord, query: &str, related_terms: &[String]) -> bool {
    let tokens = query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    if tokens.is_empty() {
        return true;
    }
    let related = related_terms
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    blob_matches(&search_blob(photo, &related), &tokens)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MomentKey {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl MomentKey {
    pub fn label(self) -> String {
        format!("{} {}, {}", month_name(self.month), self.day, self.year)
    }

    fn search_text(self) -> String {
        format!(
            "{} {:02} {:02} {} {}-{:02}-{:02}",
            self.year,
            self.month,
            self.day,
            month_name(self.month).to_lowercase(),
            self.year,
            self.month,
            self.day
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MomentGroup {
    pub key: MomentKey,
    pub label: String,
    pub start: usize,
    pub len: usize,
}

pub fn moment_groups(
    display: &[PhotoId],
    records: &HashMap<PhotoId, PhotoRecord>,
) -> Vec<MomentGroup> {
    let mut groups = Vec::<MomentGroup>::new();
    for (index, id) in display.iter().enumerate() {
        let Some(photo) = records.get(id) else {
            continue;
        };
        let key = photo_date(photo);
        if let Some(group) = groups.last_mut()
            && group.key == key
        {
            group.len += 1;
        } else {
            groups.push(MomentGroup {
                key,
                label: key.label(),
                start: index,
                len: 1,
            });
        }
    }
    groups
}

#[derive(Debug, Clone, PartialEq)]
pub struct GalleryRow {
    pub start: usize,
    pub height: f32,
    pub widths: Vec<f32>,
}

impl GalleryRow {
    pub fn len(&self) -> usize {
        self.widths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.widths.is_empty()
    }
}

/// Aspect-preserving, justified photo rows with a virtualized scroll model.
#[derive(Debug, Clone)]
pub struct GalleryLayout {
    pub rows: Vec<GalleryRow>,
    offsets: Vec<f32>,
    pub total_height: f32,
    gap: f32,
}

impl GalleryLayout {
    pub fn new(
        display: &[PhotoId],
        records: &HashMap<PhotoId, PhotoRecord>,
        available_width: f32,
        target_height: f32,
        gap: f32,
    ) -> Self {
        Self::from_range(
            display,
            records,
            0,
            display.len(),
            available_width,
            target_height,
            gap,
        )
    }

    fn from_range(
        display: &[PhotoId],
        records: &HashMap<PhotoId, PhotoRecord>,
        start: usize,
        len: usize,
        available_width: f32,
        target_height: f32,
        gap: f32,
    ) -> Self {
        let rows = justified_rows(
            display,
            records,
            start,
            len,
            available_width,
            target_height,
            gap,
        );
        let mut offsets = Vec::with_capacity(rows.len());
        let mut total_height = 0.0;
        for row in &rows {
            offsets.push(total_height);
            total_height += row.height + gap;
        }
        if !rows.is_empty() {
            total_height -= gap;
        }
        Self {
            rows,
            offsets,
            total_height,
            gap,
        }
    }

    pub fn visible_rows(&self, scroll: f32, viewport_height: f32) -> Option<(usize, usize)> {
        visible_variable_rows(
            &self.offsets,
            |index| self.rows[index].height,
            scroll,
            viewport_height,
            2.0 * 220.0,
        )
    }

    pub fn visible_indices(&self, scroll: f32, viewport_height: f32) -> Vec<usize> {
        let Some((first, last)) = self.visible_rows(scroll, viewport_height) else {
            return Vec::new();
        };
        self.rows[first..=last]
            .iter()
            .flat_map(|row| row.start..row.start + row.len())
            .collect()
    }

    pub fn top_padding(&self, first: usize) -> f32 {
        self.offsets[first]
    }

    pub fn bottom_padding(&self, last: usize) -> f32 {
        (self.total_height - self.offsets[last] - self.rows[last].height).max(0.0)
    }

    pub fn gap(&self) -> f32 {
        self.gap
    }

    pub fn scroll_fraction_for_index(&self, index: usize, viewport_height: f32) -> f32 {
        let row_index = self
            .rows
            .iter()
            .position(|row| (row.start..row.start + row.len()).contains(&index))
            .unwrap_or_default();
        let maximum = (self.total_height - viewport_height).max(1.0);
        ((self.offsets[row_index] - viewport_height * 0.35).max(0.0) / maximum).clamp(0.0, 1.0)
    }

    /// Content-space rectangle of one photo: `(y, height, x, width)`. Used by
    /// the grid→viewer shared-element transition.
    pub fn photo_rect(&self, index: usize) -> Option<(f32, f32, f32, f32)> {
        let row_index = self
            .rows
            .iter()
            .position(|row| (row.start..row.start + row.len()).contains(&index))?;
        let row = &self.rows[row_index];
        let cell = index - row.start;
        let x = row.widths[..cell].iter().sum::<f32>() + self.gap * cell as f32;
        Some((self.offsets[row_index], row.height, x, row.widths[cell]))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MomentRow {
    Header(usize),
    Photos(GalleryRow),
}

/// Variable-height virtual layout: headers and photo rows share one scroll
/// coordinate system, while only visible rows are materialized by the view.
#[derive(Debug, Clone)]
pub struct MomentLayout {
    pub groups: Vec<MomentGroup>,
    pub rows: Vec<MomentRow>,
    offsets: Vec<f32>,
    pub total_height: f32,
    header_height: f32,
    gap: f32,
}

impl MomentLayout {
    pub fn new(
        display: &[PhotoId],
        records: &HashMap<PhotoId, PhotoRecord>,
        available_width: f32,
        target_height: f32,
        gap: f32,
        header_height: f32,
    ) -> Self {
        let groups = moment_groups(display, records);
        let mut rows = Vec::new();
        let mut offsets = Vec::new();
        let mut total_height = 0.0;
        for (group_index, group) in groups.iter().enumerate() {
            offsets.push(total_height);
            rows.push(MomentRow::Header(group_index));
            total_height += header_height;
            let gallery = GalleryLayout::from_range(
                display,
                records,
                group.start,
                group.len,
                available_width,
                target_height,
                gap,
            );
            for gallery_row in gallery.rows {
                offsets.push(total_height);
                total_height += gallery_row.height + gap;
                rows.push(MomentRow::Photos(gallery_row));
            }
        }
        if !rows.is_empty() {
            total_height = (total_height - gap).max(0.0);
        }
        Self {
            groups,
            rows,
            offsets,
            total_height,
            header_height,
            gap,
        }
    }

    pub fn row_height(&self, index: usize) -> f32 {
        match self.rows[index] {
            MomentRow::Header(_) => self.header_height,
            MomentRow::Photos(ref row) => row.height,
        }
    }

    pub fn visible_rows(&self, scroll: f32, viewport_height: f32) -> Option<(usize, usize)> {
        if self.rows.is_empty() {
            return None;
        }
        visible_variable_rows(
            &self.offsets,
            |index| self.row_height(index),
            scroll,
            viewport_height,
            440.0,
        )
    }

    pub fn visible_indices(&self, scroll: f32, viewport_height: f32) -> Vec<usize> {
        let Some((first, last)) = self.visible_rows(scroll, viewport_height) else {
            return Vec::new();
        };
        self.rows[first..=last]
            .iter()
            .flat_map(|row| match row {
                MomentRow::Header(_) => 0..0,
                MomentRow::Photos(row) => row.start..row.start + row.len(),
            })
            .collect()
    }

    pub fn top_padding(&self, first: usize) -> f32 {
        self.offsets[first]
    }

    pub fn bottom_padding(&self, last: usize) -> f32 {
        (self.total_height - self.offsets[last] - self.row_height(last)).max(0.0)
    }

    pub fn group_scroll_fraction(&self, group_index: usize, viewport_height: f32) -> f32 {
        let row = self
            .rows
            .iter()
            .position(|row| matches!(row, MomentRow::Header(index) if *index == group_index))
            .unwrap_or_default();
        let maximum = (self.total_height - viewport_height).max(1.0);
        (self.offsets[row] / maximum).clamp(0.0, 1.0)
    }

    /// Bounds the scrubber widget count for very large libraries.
    pub fn scrubber_groups(&self, maximum: usize) -> Vec<usize> {
        if self.groups.len() <= maximum {
            return (0..self.groups.len()).collect();
        }
        (0..maximum)
            .map(|index| index * (self.groups.len() - 1) / (maximum - 1))
            .collect()
    }

    pub fn gap(&self) -> f32 {
        self.gap
    }

    pub fn scroll_fraction_for_index(&self, index: usize, viewport_height: f32) -> f32 {
        let row_index = self
            .rows
            .iter()
            .position(|row| match row {
                MomentRow::Header(_) => false,
                MomentRow::Photos(row) => (row.start..row.start + row.len()).contains(&index),
            })
            .unwrap_or_default();
        let maximum = (self.total_height - viewport_height).max(1.0);
        ((self.offsets[row_index] - viewport_height * 0.35).max(0.0) / maximum).clamp(0.0, 1.0)
    }

    /// Content-space rectangle of one photo: `(y, height, x, width)`. Used by
    /// the grid→viewer shared-element transition.
    pub fn photo_rect(&self, index: usize) -> Option<(f32, f32, f32, f32)> {
        let row_index = self.rows.iter().position(|row| match row {
            MomentRow::Header(_) => false,
            MomentRow::Photos(row) => (row.start..row.start + row.len()).contains(&index),
        })?;
        let MomentRow::Photos(row) = &self.rows[row_index] else {
            return None;
        };
        let cell = index - row.start;
        let x = row.widths[..cell].iter().sum::<f32>() + self.gap * cell as f32;
        Some((self.offsets[row_index], row.height, x, row.widths[cell]))
    }
}

fn visible_variable_rows(
    offsets: &[f32],
    height: impl Fn(usize) -> f32,
    scroll: f32,
    viewport_height: f32,
    overscan: f32,
) -> Option<(usize, usize)> {
    if offsets.is_empty() {
        return None;
    }
    let top = (scroll - overscan).max(0.0);
    let bottom = scroll + viewport_height + overscan;
    let first = (0..offsets.len())
        .find(|index| offsets[*index] + height(*index) >= top)
        .unwrap_or(offsets.len() - 1);
    let last = (first..offsets.len())
        .take_while(|index| offsets[*index] <= bottom)
        .last()
        .unwrap_or(first);
    Some((first, last))
}

fn justified_rows(
    display: &[PhotoId],
    records: &HashMap<PhotoId, PhotoRecord>,
    start: usize,
    len: usize,
    available_width: f32,
    target_height: f32,
    gap: f32,
) -> Vec<GalleryRow> {
    let width = available_width.max(1.0);
    let target = target_height.max(48.0);
    let end = start.saturating_add(len).min(display.len());
    let mut rows = Vec::new();
    let mut row_start = start;
    let mut aspects = Vec::<f32>::new();
    let mut aspect_sum = 0.0;

    for index in start..end {
        let aspect = display
            .get(index)
            .and_then(|id| records.get(id))
            .map(photo_aspect)
            .unwrap_or(1.0);
        aspects.push(aspect);
        aspect_sum += aspect;
        let gaps = gap * aspects.len().saturating_sub(1) as f32;
        if aspect_sum * target + gaps >= width {
            rows.push(make_gallery_row(
                row_start, &aspects, width, target, gap, true,
            ));
            row_start = index + 1;
            aspects.clear();
            aspect_sum = 0.0;
        }
    }

    if !aspects.is_empty() {
        rows.push(make_gallery_row(
            row_start, &aspects, width, target, gap, false,
        ));
    }
    rows
}

fn photo_aspect(photo: &PhotoRecord) -> f32 {
    if photo.width == 0 || photo.height == 0 {
        1.0
    } else {
        (photo.width as f32 / photo.height as f32).clamp(0.55, 2.4)
    }
}

fn make_gallery_row(
    start: usize,
    aspects: &[f32],
    available_width: f32,
    target_height: f32,
    gap: f32,
    justify: bool,
) -> GalleryRow {
    let gaps = gap * aspects.len().saturating_sub(1) as f32;
    let available_for_photos = (available_width - gaps).max(1.0);
    let aspect_sum = aspects.iter().sum::<f32>().max(0.01);
    let fitted = available_for_photos / aspect_sum;
    let height = if justify {
        fitted.clamp(target_height * 0.72, target_height * 1.28)
    } else {
        target_height.min(fitted)
    };
    let mut widths = aspects
        .iter()
        .map(|aspect| aspect * height)
        .collect::<Vec<_>>();

    if justify && (height - fitted).abs() < 0.5 {
        let used = widths.iter().sum::<f32>();
        if let Some(last) = widths.last_mut() {
            *last = (*last + available_for_photos - used).max(1.0);
        }
    }

    GalleryRow {
        start,
        height,
        widths,
    }
}

pub fn photo_date(photo: &PhotoRecord) -> MomentKey {
    // EXIF capture dates are seconds; filesystem modification values are
    // nanoseconds. Normalize before converting to a calendar day.
    let seconds = photo.capture_date.unwrap_or_else(|| {
        if photo.modified_ns > 0 {
            photo.modified_ns.div_euclid(1_000_000_000)
        } else {
            photo.indexed_at
        }
    });
    date_from_unix_seconds(seconds)
}

fn date_from_unix_seconds(seconds: i64) -> MomentKey {
    let days = seconds.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    MomentKey {
        year: year as i32,
        month: month as u8,
        day: day as u8,
    }
}

pub fn month_name(month: u8) -> &'static str {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    MONTHS
        .get(month.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("Unknown")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{PhotoCuration, ThumbnailStatus};
    use std::path::PathBuf;
    use uuid::Uuid;

    fn photo(path: &str, capture_date: Option<i64>, modified_ns: i64) -> PhotoRecord {
        PhotoRecord {
            id: PhotoId(Uuid::new_v4()),
            root_id: 1,
            path: PathBuf::from(path),
            file_size: 1,
            modified_ns,
            width: 4000,
            height: 3000,
            capture_date,
            orientation: None,
            gps_latitude: None,
            gps_longitude: None,
            content_hash: None,
            thumbnail_status: ThumbnailStatus::Ready,
            indexed_at: 0,
            curation: PhotoCuration::default(),
            edit_recipe: crate::edits::EditRecipe::default(),
        }
    }

    #[test]
    fn search_is_tokenized_and_uses_stable_and_related_fields() {
        let mut photo = photo(
            "/Pictures/Holidays/Beach Sunset.JPG",
            Some(1_704_153_600),
            0,
        );
        photo.curation.caption = Some("Last evening".to_owned());
        let related = vec!["Summer album".to_owned(), "Fujifilm X-T5".to_owned()];
        assert!(matches_search(&photo, "holidays sunset", &related));
        assert!(matches_search(&photo, "evening 2024", &related));
        assert!(matches_search(&photo, "summer x-t5", &related));
        assert!(!matches_search(&photo, "winter", &related));
    }

    #[test]
    fn filters_match_star_state_and_extension() {
        let mut photo = photo("/Pictures/keeper.jpeg", None, 0);
        photo.curation.starred = true;
        assert!(
            LibraryFilter {
                star: Some(StarFilter::Starred),
                photo_type: Some(PhotoType::Jpeg),
            }
            .matches(&photo)
        );
        assert!(
            !LibraryFilter {
                star: Some(StarFilter::Unstarred),
                photo_type: None,
            }
            .matches(&photo)
        );
    }

    #[test]
    fn moments_group_by_capture_day_with_modified_fallback() {
        let first = photo("/a.jpg", Some(1_704_153_600), 0); // 2024-01-02
        let second = photo("/b.jpg", Some(1_704_189_000), 0);
        let fallback = photo("/c.jpg", None, 1_704_240_000_000_000_000);
        let display = vec![first.id, second.id, fallback.id];
        let records = [first, second, fallback]
            .into_iter()
            .map(|photo| (photo.id, photo))
            .collect();
        let groups = moment_groups(&display, &records);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].label, "January 2, 2024");
        assert_eq!(groups[0].len, 2);
        assert_eq!(groups[1].label, "January 3, 2024");
    }

    #[test]
    fn moment_layout_virtualizes_headers_and_photo_rows() {
        let photos = (0..100)
            .map(|index| photo(&format!("/{index}.jpg"), Some(1_704_153_600), 0))
            .collect::<Vec<_>>();
        let display = photos.iter().map(|photo| photo.id).collect::<Vec<_>>();
        let records = photos.into_iter().map(|photo| (photo.id, photo)).collect();
        let layout = MomentLayout::new(&display, &records, 900.0, 180.0, 8.0, 40.0);
        assert_eq!(layout.groups.len(), 1);
        assert!(layout.rows.len() > 20);
        assert!(layout.visible_indices(0.0, 500.0).len() < 40);
        assert_eq!(layout.scrubber_groups(24), vec![0]);
    }

    #[test]
    fn gallery_layout_preserves_aspect_ratio_and_fills_complete_rows() {
        let mut photos = (0..8)
            .map(|index| photo(&format!("/{index}.jpg"), None, 0))
            .collect::<Vec<_>>();
        photos[0].width = 3000;
        photos[0].height = 3000;
        let display = photos.iter().map(|photo| photo.id).collect::<Vec<_>>();
        let records = photos.into_iter().map(|photo| (photo.id, photo)).collect();
        let layout = GalleryLayout::new(&display, &records, 900.0, 180.0, 8.0);
        assert!(!layout.rows.is_empty());
        let first = &layout.rows[0];
        assert!(first.widths[1] > first.widths[0]);
        assert!(layout.total_height > first.height);
    }
}
