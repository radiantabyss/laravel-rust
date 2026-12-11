//Mailgun transport (MAIL_MAILER=mailgun) and the RA mail layout. Mail goes out in the
//background, like RA's MailSender on the sync queue: a request never waits on the provider.

use laravel::http::client;
use laravel::mail::{self, Email, Message, SentMessage, Transport};
use serde::Deserialize;

use crate::config;

#[derive(Clone, laravel::config::Section)]
pub struct MailgunConfig {
    #[env("MAILGUN_DOMAIN", default = "")]
    pub domain: String,
    #[env("MAILGUN_SECRET", default = "")]
    pub secret: String,
    //api.mailgun.net, or api.eu.mailgun.net for an EU domain
    #[env("MAILGUN_ENDPOINT", default = "api.mailgun.net")]
    pub endpoint: String,
}

pub struct MailgunTransport {
    pub config: MailgunConfig,
}

#[derive(Deserialize)]
struct Queued {
    id: String,
}

impl Transport for MailgunTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let endpoint = if self.config.endpoint.is_empty() { "api.mailgun.net" } else { self.config.endpoint.as_str() };
        let url = format!("https://{endpoint}/v3/{}/messages", self.config.domain);

        let mut form: Vec<(String, String)> = vec![
            ("from".to_owned(), email.from().to_string()),
            ("subject".to_owned(), email.subject().to_owned()),
        ];
        for to in email.to() {
            form.push(("to".to_owned(), to.to_string()));
        }
        if let Some(html) = email.html() {
            form.push(("html".to_owned(), html.to_owned()));
        }
        if let Some(text) = email.text() {
            form.push(("text".to_owned(), text.to_owned()));
        }

        let queued: Queued = client::post(url)
            .basic_auth("api", &self.config.secret)
            .form(form)
            .ensure_successful()
            .await?
            .json()?;

        Ok(SentMessage::new(queued.id))
    }
}

//sends an RA mail: the body html wrapped in the app's mail layout
pub fn send(to: &str, subject: &str, body: &str) -> laravel::Result<()> {
    let message = Message::new().subject(subject).html(layout(body));
    mail::to(to.to_owned()).send_background(message)?;
    Ok(())
}

//the layout of Common::partials.header/footer: the logo, a centered body, the app name
pub fn layout(body: &str) -> String {
    let front_url = &config().front_url;
    let app_name = &laravel::config().app.name;

    format!(r#"<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN" "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd">
<html xmlns="http://www.w3.org/1999/xhtml">
    <head>
        <meta http-equiv="Content-Type" content="text/html; charset=UTF-8" />
        <style type="text/css">
            body {{ font-family: Arial, sans-serif; margin: 0; padding: 0; }}
            img {{ border: 0 none; height: auto; line-height: 100%; outline: none; text-decoration: none; }}
            table, td {{ border-collapse: collapse; }}
            #bodyTable {{ height: 100% !important; margin: 0; padding: 0; width: 100% !important; }}
            .title {{ font-size: 22px; line-height: 30px; color: #1f2a37; margin-bottom: 14px; }}
            .normal-text {{ font-size: 15px; line-height: 22px; color: #4b5563; }}
            .text-center {{ text-align: center; }}
            .btn {{ display: inline-block; padding: 12px 26px; border-radius: 6px; text-decoration: none; font-weight: bold; }}
            .btn--primary {{ background: #26547c; color: #ffffff !important; }}
        </style>
    </head>
    <body>
        <center>
            <table border="0" cellpadding="0" cellspacing="0" height="100%" width="100%" id="bodyTable" style="background: #FCFDFF">
                <tr>
                    <td align="center" valign="top">
                        <table border="0" cellpadding="0" cellspacing="0" width="560" id="emailContainer">
                            <tr>
                                <td align="center" valign="top" style="padding-top: 36px; padding-bottom: 33px;">
                                    <img src="{front_url}/images/logo.png" style="width: 127px; height: 45px;" width="127" height="45" />
                                </td>
                            </tr>
                            <tr>
                                <td align="center" valign="top">
                                    {body}
                                </td>
                            </tr>
                            <tr>
                                <td align="center" valign="top" style="padding-top: 56px; padding-bottom: 90px; font-size: 11px; line-height: 13px; color: #82888d;">
                                    {app_name}
                                </td>
                            </tr>
                        </table>
                    </td>
                </tr>
            </table>
        </center>
    </body>
</html>"#)
}

//escapes text put into a mail's html
pub fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
