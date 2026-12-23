//! Chiffrement entre amis. Les clés privées restent dans le coffre-fort de Windows.
//!
//! - Identité : une clé Ed25519 (se présenter au relais) et une clé X25519 (chiffrer).
//! - Invitation : un code de 80 bits, transmis par l'utilisateur. Le relais n'en voit que l'empreinte ;
//!   il ne peut donc ni lire ni remplacer les cartes échangées, qui contiennent les clés publiques.
//! - Message : boîte X25519 + XChaCha20-Poly1305, lisible des deux seuls correspondants.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use chacha20poly1305::{
    aead::{rand_core::RngCore, Aead, AeadCore, KeyInit, OsRng},
    XChaCha20Poly1305, XNonce,
};
use crypto_box::{ChaChaBox, PublicKey, SecretKey};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Alphabet sans lettres ambiguës (ni I, L, O, U).
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const NONCE: usize = 24;

fn bytes32(s: &str) -> Option<[u8; 32]> {
    B64.decode(s).ok()?.try_into().ok()
}

pub struct Identity {
    sign: SigningKey,
    secret: SecretKey,
}

impl Identity {
    pub fn new() -> Self {
        Identity { sign: SigningKey::generate(&mut OsRng), secret: SecretKey::generate(&mut OsRng) }
    }
    /// Forme rangée dans le coffre-fort.
    pub fn to_text(&self) -> String {
        format!("{}.{}", B64.encode(self.sign.to_bytes()), B64.encode(self.secret.to_bytes()))
    }
    pub fn from_text(s: &str) -> Option<Self> {
        let (a, b) = s.split_once('.')?;
        Some(Identity { sign: SigningKey::from_bytes(&bytes32(a)?), secret: SecretKey::from(bytes32(b)?) })
    }
    /// Clé publique, qui sert d'identifiant.
    pub fn id(&self) -> String {
        B64.encode(self.sign.verifying_key().to_bytes())
    }
    /// Réponse au défi du relais, valable pour cette adresse seulement.
    pub fn answer(&self, host: &str, nonce: &str) -> String {
        B64.encode(self.sign.sign(format!("pulse-relais-1|{host}|{nonce}").as_bytes()).to_bytes())
    }
    pub fn card(&self, name: &str) -> Card {
        let key = B64.encode(self.secret.public_key().as_bytes());
        let proof = B64.encode(self.sign.sign(format!("pulse-carte-1|{key}").as_bytes()).to_bytes());
        Card { id: self.id(), key, name: name.into(), proof }
    }

    pub fn write(&self, key: &str, letter: &Letter) -> Option<String> {
        let nonce = ChaChaBox::generate_nonce(&mut OsRng);
        let sealed = ChaChaBox::new(&PublicKey::from(bytes32(key)?), &self.secret).encrypt(&nonce, serde_json::to_vec(letter).ok()?.as_slice()).ok()?;
        Some(B64.encode([nonce.as_slice(), &sealed].concat()))
    }
    /// Ouvre un message. L'expéditeur, le destinataire et le numéro écrits dedans doivent correspondre à
    /// l'enveloppe : le relais ne peut ni renvoyer un message à son auteur, ni en attribuer un à un autre.
    pub fn read(&self, key: &str, from: &str, id: &str, body: &str) -> Option<Letter> {
        let raw = B64.decode(body).ok()?;
        let (nonce, sealed) = raw.split_at_checked(NONCE)?;
        let open = ChaChaBox::new(&PublicKey::from(bytes32(key)?), &self.secret).decrypt(XNonce::from_slice(nonce), sealed).ok()?;
        let l: Letter = serde_json::from_slice(&open).ok()?;
        (l.from == from && l.to == self.id() && l.id == id).then_some(l)
    }
}

/// Carte de visite échangée pendant l'ajout.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub key: String,
    pub name: String,
    proof: String,
}

impl Card {
    /// La clé de chiffrement appartient bien à `from`, tel que le relais l'a identifié.
    pub fn is_from(&self, from: &str) -> bool {
        let check = || {
            let sign = VerifyingKey::from_bytes(&bytes32(&self.id)?).ok()?;
            let proof: [u8; 64] = B64.decode(&self.proof).ok()?.try_into().ok()?;
            sign.verify(format!("pulse-carte-1|{}", self.key).as_bytes(), &Signature::from_bytes(&proof)).ok()
        };
        self.id == from && check().is_some()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Letter {
    pub id: String,
    pub from: String,
    pub to: String,
    /// Nom actuel de l'expéditeur : un changement suit avec le message.
    pub name: String,
    pub text: String,
    /// Millisecondes, à l'heure de l'expéditeur.
    pub at: i64,
}

/// Code d'invitation : 16 caractères, soit 80 bits tirés au hasard.
#[derive(Clone, Debug, PartialEq)]
pub struct Code(String);

impl Code {
    pub fn new() -> Self {
        let mut raw = [0u8; 16];
        OsRng.fill_bytes(&mut raw);
        Code(raw.iter().map(|b| ALPHABET[(b & 31) as usize] as char).collect())
    }
    /// Tolère les minuscules, les espaces, les tirets et les lettres ambiguës.
    pub fn parse(s: &str) -> Option<Self> {
        let c: String = s
            .to_uppercase()
            .chars()
            .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '–' | '—' | '.' | '«' | '»' | '"'))
            .map(|c| match c {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            })
            .collect();
        (c.len() == 16 && c.bytes().all(|b| ALPHABET.contains(&b))).then_some(Code(c))
    }
    pub fn shown(&self) -> String {
        self.0.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-")
    }
    fn derive(&self, what: &str) -> [u8; 32] {
        Sha256::digest(format!("pulse-invitation-1|{what}|{}", self.0)).into()
    }
    /// Ce que le relais voit : une empreinte, d'où le code ne peut pas être retrouvé.
    pub fn lookup(&self) -> String {
        B64.encode(self.derive("recherche"))
    }
    pub fn seal<T: Serialize>(&self, v: &T) -> Option<String> {
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let sealed = XChaCha20Poly1305::new(&self.derive("cle").into()).encrypt(&nonce, serde_json::to_vec(v).ok()?.as_slice()).ok()?;
        Some(B64.encode([nonce.as_slice(), &sealed].concat()))
    }
    pub fn open<T: DeserializeOwned>(&self, s: &str) -> Option<T> {
        let raw = B64.decode(s).ok()?;
        let (nonce, sealed) = raw.split_at_checked(NONCE)?;
        let open = XChaCha20Poly1305::new(&self.derive("cle").into()).decrypt(XNonce::from_slice(nonce), sealed).ok()?;
        serde_json::from_slice(&open).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letter(from: &Identity, to: &Identity) -> Letter {
        Letter { id: "message-1".into(), from: from.id(), to: to.id(), name: "Léa".into(), text: "J'arrive 👋".into(), at: 5 }
    }

    #[test]
    fn only_the_friend_can_read() {
        let (a, b, c) = (Identity::new(), Identity::new(), Identity::new());
        let (ka, kb) = (a.card("A").key, b.card("B").key);
        let l = letter(&a, &b);
        let body = a.write(&kb, &l).unwrap();
        assert!(!body.contains("arrive"));
        assert_eq!(b.read(&ka, &a.id(), "message-1", &body), Some(l.clone()));
        // Un tiers, un autre numéro, un autre expéditeur annoncé, ou un octet changé : rien.
        assert_eq!(c.read(&ka, &a.id(), "message-1", &body), None);
        assert_eq!(b.read(&ka, &a.id(), "message-2", &body), None);
        assert_eq!(b.read(&ka, &c.id(), "message-1", &body), None);
        let mut raw = B64.decode(&body).unwrap();
        *raw.last_mut().unwrap() ^= 1;
        assert_eq!(b.read(&ka, &a.id(), "message-1", &B64.encode(raw)), None);
        // Renvoyé à son auteur comme s'il venait de l'ami : refusé.
        assert_eq!(a.read(&kb, &b.id(), "message-1", &body), None);
        assert_eq!(b.read(&ka, &a.id(), "message-1", "court"), None);
    }

    #[test]
    fn exchanges_cards_with_a_code() {
        let (a, b) = (Identity::new(), Identity::new());
        let code = Code::new();
        assert_eq!(code.shown().len(), 19);
        assert_eq!(Code::parse(&format!(" {} ", code.shown().to_lowercase().replace('-', " "))), Some(code.clone()));
        assert_eq!(Code::parse("ABCD-EFGH-JKMN-PQRO"), Code::parse("abcd efgh jkmn pqr0"));
        for bad in ["", "ABCD-EFGH-JKMN", "ABCD-EFGH-JKMN-PQRU", "ABCD-EFGH-JKMN-PQRST"] {
            assert_eq!(Code::parse(bad), None, "{bad}");
        }
        let sealed = code.seal(&a.card("Léa")).unwrap();
        let card: Card = code.open(&sealed).unwrap();
        assert!(card.is_from(&a.id()) && card.name == "Léa");
        assert!(!card.is_from(&b.id()));
        // Clé de chiffrement remplacée en route : la preuve ne correspond plus.
        assert!(!Card { key: b.card("x").key, ..card }.is_from(&a.id()));
        assert_eq!(Code::new().open::<Card>(&sealed), None);
        assert_ne!(code.lookup(), Code::new().lookup());
    }

    #[test]
    fn keeps_its_identity() {
        let a = Identity::new();
        let back = Identity::from_text(&a.to_text()).unwrap();
        assert_eq!((back.id(), back.card("x").key), (a.id(), a.card("x").key));
        assert_eq!(a.id().len(), 43);
        assert_eq!(a.answer("hote", "n").len(), 86);
        assert_ne!(a.answer("hote", "n"), a.answer("autre", "n"));
        assert!(Identity::from_text("abc").is_none());
    }
}
