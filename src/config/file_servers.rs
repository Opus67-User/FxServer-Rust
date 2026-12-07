use regress::Regex;

struct Mapping {
    pattern: String,
    matcher: Regex,
    url: String,
}

#[derive(Default)]
pub(crate) struct FileServers(Vec<Mapping>);

impl FileServers {
    pub(crate) fn add(&mut self, pattern: &str, url: &str) -> Result<(), regress::Error> {
        Regex::new(pattern)?;
        let matcher = Regex::new(&format!("^(?:{pattern})$"))?;
        self.0.push(Mapping {
            pattern: pattern.to_owned(),
            matcher,
            url: url.to_owned(),
        });
        Ok(())
    }

    pub(crate) fn remove(&mut self, pattern: &str) {
        self.0.retain(|entry| entry.pattern != pattern);
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .map(|entry| (entry.pattern.as_str(), entry.url.as_str()))
    }

    pub(crate) fn url(&self, resource: &str) -> Option<&str> {
        self.0.iter().find_map(|entry| {
            entry
                .matcher
                .find(resource)
                .filter(|found| found.range() == (0..resource.len()))
                .map(|_| entry.url.as_str())
        })
    }
}
