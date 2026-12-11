//Laravel's Str helpers the RA domains use.

use rand::Rng;
use rand::distr::Alphanumeric;

//Str::random(): letters and digits
pub fn random(length: usize) -> String {
    rand::rng().sample_iter(&Alphanumeric).take(length).map(char::from).collect()
}

//lowercase letters only, like the channel codes
pub fn random_lower(length: usize) -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
    let mut rng = rand::rng();
    (0..length).map(|_| CHARS[rng.random_range(0..CHARS.len())] as char).collect()
}

//Str::uuid()
pub fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

//Str::slug(): ascii lowercase words joined by dashes
pub fn slug(value: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;

    for character in value.chars() {
        let character = fold(character);
        if character.is_ascii_alphanumeric() {
            if dash && !slug.is_empty() {
                slug.push('-');
            }
            dash = false;
            slug.push(character.to_ascii_lowercase());
        }
        else {
            dash = true;
        }
    }

    slug
}

//the plain letter under a few common accents, so "café" slugs to "cafe"
fn fold(character: char) -> char {
    match character {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ă' | 'ą' => 'a',
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ă' | 'Ą' => 'A',
        'è' | 'é' | 'ê' | 'ë' | 'ę' => 'e',
        'È' | 'É' | 'Ê' | 'Ë' | 'Ę' => 'E',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'Ì' | 'Í' | 'Î' | 'Ï' => 'I',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => 'O',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'Ù' | 'Ú' | 'Û' | 'Ü' => 'U',
        'ș' | 'ş' | 'ś' => 's',
        'Ș' | 'Ş' | 'Ś' => 'S',
        'ț' | 'ţ' => 't',
        'Ț' | 'Ţ' => 'T',
        'ç' | 'ć' | 'č' => 'c',
        'Ç' | 'Ć' | 'Č' => 'C',
        'ñ' | 'ń' => 'n',
        'Ñ' | 'Ń' => 'N',
        'ý' | 'ÿ' => 'y',
        'ž' | 'ź' | 'ż' => 'z',
        'Ž' | 'Ź' | 'Ż' => 'Z',
        'ł' => 'l',
        'Ł' => 'L',
        other => other,
    }
}

//Str::limit() without the ending: at most `limit` characters
pub fn limit(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}
