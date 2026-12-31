//! Embedded translation catalog loader with strict key parity.

use open_audioctl_contract::LocaleCatalog;

pub use open_audioctl_driver_runtime::i18n::tr;

/// Build the driver's embedded [`LocaleCatalog`].
///
/// # Errors
///
/// Returns [`serde_json::Error`] if a compiled-in JSON catalog is malformed.
pub fn load_catalog() -> Result<LocaleCatalog, serde_json::Error> {
    let mut catalog = LocaleCatalog::new();
    for (tag, json) in [
        ("en", include_str!("../../i18n/en.json")),
        ("ru", include_str!("../../i18n/ru.json")),
        ("zh-CN", include_str!("../../i18n/zh-CN.json")),
        ("zh-TW", include_str!("../../i18n/zh-TW.json")),
        ("ja", include_str!("../../i18n/ja.json")),
        ("ko", include_str!("../../i18n/ko.json")),
        ("ar", include_str!("../../i18n/ar.json")),
        ("es", include_str!("../../i18n/es.json")),
        ("fr", include_str!("../../i18n/fr.json")),
        ("de", include_str!("../../i18n/de.json")),
        ("pt", include_str!("../../i18n/pt.json")),
        ("it", include_str!("../../i18n/it.json")),
        ("tr", include_str!("../../i18n/tr.json")),
        ("pl", include_str!("../../i18n/pl.json")),
        ("uk", include_str!("../../i18n/uk.json")),
    ] {
        catalog.insert_json(tag, json)?;
    }
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use open_audioctl_contract::Locale;

    use super::*;

    #[test]
    fn embedded_catalogs_pass_strict_completeness_check() {
        let catalog = load_catalog().expect("embedded catalogs must parse");
        assert_eq!(
            catalog.locales(),
            [
                "ar", "de", "en", "es", "fr", "it", "ja", "ko", "pl", "pt", "ru", "tr", "uk",
                "zh-CN", "zh-TW",
            ]
        );
        catalog
            .validate_completeness()
            .expect("embedded catalogs must contain exact non-empty matching keys");

        let ru = catalog.for_locale(&Locale::parse("ru_RU.UTF-8"));
        assert_eq!(ru.locale_tag(), "ru");
        assert_eq!(
            tr(&ru, "section.diagnostics.title").expect("ru diagnostics title"),
            "Диагностика"
        );

        let en = catalog.for_locale(&Locale::parse("zz_ZZ"));
        assert_eq!(en.locale_tag(), "en");
        assert_eq!(
            tr(&en, "section.diagnostics.title").expect("en diagnostics title"),
            "Diagnostics"
        );
    }

    #[test]
    fn linux_locales_resolve_translated_titles() {
        let catalog = load_catalog().expect("embedded catalogs must parse");
        for (locale, tag, title) in [
            ("zh_CN.UTF-8", "zh-CN", "诊断"),
            ("zh_TW.UTF-8", "zh-TW", "診斷"),
            ("ja_JP.UTF-8", "ja", "診断"),
            ("ko_KR.UTF-8", "ko", "진단"),
            ("ar_SA.UTF-8", "ar", "التشخيص"),
        ] {
            let resolved = catalog.for_locale(&Locale::parse(locale));
            assert_eq!(resolved.locale_tag(), tag, "{locale}");
            assert_eq!(
                tr(&resolved, "section.diagnostics.title").expect("translated title"),
                title,
                "{locale}"
            );
        }
    }
}
