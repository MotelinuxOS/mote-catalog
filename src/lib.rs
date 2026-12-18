use serde::Deserialize;
use std::collections::HashSet;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    apps: Vec<App>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub id: String,
    pub name: String,
    pub description: String,
    pub provides: String,
    pub source: String,
    pub packages: Vec<String>,
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub recommended: bool,
    #[serde(default)]
    pub previews: Vec<String>,
}

fn valid(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-+._".contains(&c))
}

impl Catalog {
    pub fn bundled() -> Result<Self, String> {
        Self::parse(include_str!("../catalog.toml"))
    }
    pub fn empty() -> Self {
        Self { apps: Vec::new() }
    }
    pub fn parse(raw: &str) -> Result<Self, String> {
        let catalog: Self = toml::from_str(raw).map_err(|e| e.to_string())?;
        let mut ids = HashSet::new();
        for a in &catalog.apps {
            if !valid(&a.id)
                || !ids.insert(&a.id)
                || !valid(&a.provides)
                || !matches!(a.source.as_str(), "extra" | "core" | "mote")
                || a.packages.is_empty()
                || !a.packages.iter().all(|p| valid(p))
                || a.previews.len() > 8
                || !a.previews.iter().all(|p| valid(p))
                || [&a.name, &a.description]
                    .iter()
                    .any(|v| v.trim().is_empty() || v.chars().any(char::is_control))
            {
                return Err("目录条目无效或 ID 重复".into());
            }
        }
        Ok(catalog)
    }
    pub fn apps(&self) -> &[App] {
        &self.apps
    }
    pub fn find(&self, id: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.id == id)
    }
    pub fn search(&self, q: &str) -> impl Iterator<Item = &App> {
        let q = q.trim().to_lowercase();
        self.apps.iter().filter(move |a| {
            [&a.id, &a.name, &a.description, &a.provides]
                .iter()
                .any(|v| v.to_lowercase().contains(&q))
        })
    }
    pub fn recommended_ids(&self) -> Vec<String> {
        self.apps
            .iter()
            .filter(|a| a.recommended && !a.pending)
            .map(|a| a.id.clone())
            .collect()
    }
    pub fn plan(&self, id: &str) -> Result<Vec<String>, String> {
        let app = self.apps.iter().find(|a| a.id == id).ok_or("未知应用")?;
        if app.pending {
            return Err("软件包待验证，暂不可安装".into());
        }
        Ok(app
            .packages
            .iter()
            .map(|p| format!("{}/{p}", app.source))
            .collect())
    }
    pub fn validate_selection(&self, ids: &[String]) -> Result<(), String> {
        if ids.len() > 64 {
            return Err("选择的软件过多".into());
        }
        let mut seen = HashSet::new();
        for id in ids {
            if !seen.insert(id.as_str()) {
                return Err("软件选择包含重复项".into());
            }
            self.plan(id)?;
        }
        Ok(())
    }
    pub fn plan_many(&self, ids: &[String]) -> Result<Vec<String>, String> {
        self.validate_selection(ids)?;
        let mut out = Vec::new();
        for id in ids {
            for spec in self.plan(id)? {
                if !out.contains(&spec) {
                    out.push(spec);
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search() {
        let c = Catalog::bundled().unwrap();
        assert_eq!(c.search("备份").count(), 2);
        assert_eq!(c.search("KITTY").count(), 1);
    }
    #[test]
    fn gate() {
        let c = Catalog::bundled().unwrap();
        assert!(c.plan("vykar").is_err());
        assert!(c.plan("unknown").is_err());
        assert_eq!(c.plan("foot").unwrap(), ["extra/foot"]);
        assert_eq!(c.find("foot").unwrap().previews.len(), 2);
    }
    #[test]
    fn selection_and_recommended() {
        let c = Catalog::bundled().unwrap();
        assert_eq!(
            c.recommended_ids(),
            vec!["foot".to_string(), "thunar".to_string()]
        );
        assert_eq!(
            c.plan_many(&["foot".into(), "kitty".into(), "foot".into()])
                .unwrap_err(),
            "软件选择包含重复项"
        );
        assert_eq!(
            c.plan_many(&["foot".into(), "kitty".into()]).unwrap(),
            vec!["extra/foot".to_string(), "extra/kitty".to_string()]
        );
        assert!(c.validate_selection(&["vykar".into()]).is_err());
        assert!(c.validate_selection(&["mote-software".into()]).is_err());
    }
    #[test]
    fn invalid() {
        let raw = include_str!("../catalog.toml");
        for s in [
            raw.repeat(2),
            raw.replace("[\"foot\"]", "[\"--help\"]"),
            format!("{raw}\nscript='foo'"),
        ] {
            assert!(Catalog::parse(&s).is_err())
        }
    }
}
