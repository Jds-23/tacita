use core::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

pub struct Friendbot {
    http: reqwest::Client,
    url: String,
}

impl Friendbot {
    pub fn new(url: &str) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            url: url.to_owned(),
        })
    }

    pub async fn fund(&self, address: &str) -> bool {
        let answer = self.http.get(&self.url).query(&[("addr", address)]).send().await;
        answer.is_ok_and(|answer| answer.status().is_success())
    }
}
