use oxleaf::prelude::*;

/// The settings of a site: its name, contact address and social links.
#[derive(ContentType)]
#[content_type(non_routable)]
#[label(en = "Settings", nl = "Instellingen")]
pub struct Settings {
    #[field(required, max = 80)]
    pub site_name: String,
    #[shared]
    pub contact_email: Option<Email>,
    #[field(max = 5)]
    pub social_links: List<SocialLink>,
}

/// One social link of the settings.
#[derive(FieldGroup)]
pub struct SocialLink {
    #[field(required)]
    pub network: Option<Network>,
    #[field(required)]
    pub link: Option<Link>,
}

/// The network of a social link.
#[derive(Options, Debug)]
pub enum Network {
    Mastodon,
    #[option(value = "linkedin")]
    #[label(en = "LinkedIn")]
    LinkedIn,
    #[option(value = "github")]
    #[label(en = "GitHub")]
    GitHub,
}
