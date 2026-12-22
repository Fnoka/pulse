//! Connexion : temps de réponse, stabilité et vitesse des serveurs de noms (DNS).
use super::{Finding, Fix, State};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};
use tokio::net::{TcpStream, UdpSocket};

const PINGS: usize = 14;
const LIMIT: Duration = Duration::from_millis(900);
/// Adresse très proche de presque tous les fournisseurs (Cloudflare).
const INTERNET: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);
const SITES: [&str; 6] = ["www.google.com", "www.youtube.com", "store.steampowered.com", "discord.com", "www.wikipedia.org", "www.amazon.fr"];

pub struct Dns {
    pub id: &'static str,
    pub name: &'static str,
    pub servers: [&'static str; 4],
}

pub const DNS: [Dns; 3] = [
    Dns { id: "cloudflare", name: "Cloudflare", servers: ["1.1.1.1", "1.0.0.1", "2606:4700:4700::1111", "2606:4700:4700::1001"] },
    Dns { id: "google", name: "Google", servers: ["8.8.8.8", "8.8.4.4", "2001:4860:4860::8888", "2001:4860:4860::8844"] },
    Dns { id: "quad9", name: "Quad9", servers: ["9.9.9.9", "149.112.112.112", "2620:fe::fe", "2620:fe::9"] },
];

/// Carte réseau utilisée pour internet.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Link {
    pub index: u32,
    pub name: String,
    pub gateway: String,
    /// 6 : câble · 71 : Wi-Fi.
    pub kind: u32,
    /// Bits par seconde.
    pub speed: u64,
    pub dns: Vec<String>,
    /// Serveurs fixés à la main ; vide : donnés par la box.
    pub fixed: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quality {
    pub ping: f64,
    pub jitter: f64,
    /// Part perdue, de 0 à 1.
    pub loss: f64,
}

fn median(v: &[f64]) -> Option<f64> {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    (!v.is_empty()).then(|| v[v.len() / 2])
}

/// `None` : aucune réponse du tout.
pub fn quality(times: &[Option<f64>]) -> Option<Quality> {
    let ok: Vec<f64> = times.iter().flatten().copied().collect();
    let ping = median(&ok)?;
    let gaps: Vec<f64> = ok.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    Some(Quality { ping, jitter: if gaps.is_empty() { 0.0 } else { gaps.iter().sum::<f64>() / gaps.len() as f64 }, loss: 1.0 - ok.len() as f64 / times.len() as f64 })
}

#[cfg(windows)]
fn echo(ip: Ipv4Addr) -> Option<f64> {
    use windows::Win32::NetworkManagement::IpHelper::{IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY};
    unsafe {
        let h = IcmpCreateFile().ok()?;
        let data = [0u8; 32];
        // La réponse doit pouvoir contenir l'en-tête, les données et 8 octets d'erreur ; u64 pour l'alignement.
        let mut reply = [0u64; 32];
        let t = Instant::now();
        let n = IcmpSendEcho(h, u32::from_ne_bytes(ip.octets()), data.as_ptr().cast(), data.len() as u16, None, reply.as_mut_ptr().cast(), std::mem::size_of_val(&reply) as u32, LIMIT.as_millis() as u32);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let ok = n > 0 && (*reply.as_ptr().cast::<ICMP_ECHO_REPLY>()).Status == 0;
        let _ = IcmpCloseHandle(h);
        ok.then_some(ms)
    }
}

async fn ping(ip: Ipv4Addr) -> Vec<Option<f64>> {
    #[cfg(windows)]
    {
        tokio::task::spawn_blocking(move || {
            (0..PINGS)
                .map(|_| {
                    let r = echo(ip);
                    std::thread::sleep(Duration::from_millis(60));
                    r
                })
                .collect()
        })
        .await
        .unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        let _ = ip;
        vec![]
    }
}

/// Durée d'ouverture d'une connexion : un aller-retour, même quand le ping est bloqué.
pub async fn knock(addr: SocketAddr, times: usize) -> Vec<Option<f64>> {
    let mut out = vec![];
    for _ in 0..times {
        let t = Instant::now();
        let ok = matches!(tokio::time::timeout(LIMIT, TcpStream::connect(addr)).await, Ok(Ok(_)));
        out.push(ok.then(|| t.elapsed().as_secs_f64() * 1000.0));
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    out
}

/// Question DNS : adresse IPv4 d'un site.
fn question(id: u16, name: &str) -> Vec<u8> {
    let mut q = id.to_be_bytes().to_vec();
    q.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for part in name.split('.') {
        q.push(part.len() as u8);
        q.extend(part.as_bytes());
    }
    q.extend([0, 0, 1, 0, 1]);
    q
}

async fn ask(server: SocketAddr, id: u16, site: &str) -> Option<f64> {
    let local: SocketAddr = if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }.parse().ok()?;
    let s = UdpSocket::bind(local).await.ok()?;
    s.connect(server).await.ok()?;
    let t = Instant::now();
    s.send(&question(id, site)).await.ok()?;
    let mut buf = [0u8; 1500];
    let n = tokio::time::timeout(LIMIT, s.recv(&mut buf)).await.ok()?.ok()?;
    (n >= 12 && buf[..2] == id.to_be_bytes() && buf[3] & 0x0f == 0).then(|| t.elapsed().as_secs_f64() * 1000.0)
}

/// Temps de réponse habituel d'un serveur DNS, en millisecondes. `None` : il ne répond pas.
pub async fn dns_time(server: SocketAddr) -> Option<f64> {
    // Premier passage pour rien : le serveur met les adresses en mémoire.
    let mut alive = false;
    for (i, site) in SITES.iter().enumerate() {
        alive |= ask(server, 0x5000 + i as u16, site).await.is_some();
        if !alive && i == 1 {
            return None;
        }
    }
    let mut times = vec![];
    for i in 0..SITES.len() * 2 {
        // Sans réponse : compté comme le délai maximal.
        times.push(ask(server, 0x6000 + i as u16, SITES[i % SITES.len()]).await.unwrap_or(LIMIT.as_secs_f64() * 1000.0));
    }
    median(&times)
}

pub struct Measures {
    pub link: Option<Link>,
    pub gateway: Option<Quality>,
    pub internet: Option<Quality>,
    /// Serveur actuel, puis (identifiant, temps) de chaque alternative.
    pub dns: Option<f64>,
    pub others: Vec<(&'static str, f64)>,
}

pub async fn measure(link: Option<Link>) -> Measures {
    let gateway: Option<Ipv4Addr> = link.as_ref().and_then(|l| l.gateway.parse().ok());
    let current = link.as_ref().and_then(|l| l.dns.first()).and_then(|d| d.parse::<IpAddr>().ok());
    // Un essai après l'autre : en parallèle, ils se gêneraient.
    let near = match gateway {
        Some(g) => quality(&ping(g).await),
        None => None,
    };
    let mut internet = quality(&ping(INTERNET).await);
    if internet.is_none() {
        internet = quality(&knock((INTERNET, 443).into(), PINGS).await);
    }
    let dns = match current {
        Some(ip) => dns_time(SocketAddr::new(ip, 53)).await,
        None => None,
    };
    let mut others = vec![];
    for d in &DNS {
        if let Some(t) = dns_time(SocketAddr::new(d.servers[0].parse().unwrap(), 53)).await {
            others.push((d.id, t));
        }
    }
    Measures { link, gateway: near, internet, dns, others }
}

fn ms(v: f64) -> String {
    if v < 1.0 { "moins de 1 ms".into() } else { format!("{v:.0} ms") }
}

pub fn findings(m: &Measures) -> Vec<Finding> {
    let mut out = vec![];
    let wifi = m.link.as_ref().map(|l| l.kind == 71).unwrap_or(false);
    let Some(net) = m.internet else {
        out.push(Finding::new("net:off", State::Advice, "Pas de réponse d'internet", "Vérifiez que la box est allumée et que le PC est connecté, puis relancez l'analyse.").link("Réseau", "ms-settings:network-status"));
        return out;
    };
    // --- Stabilité, et d'où vient le problème
    let shaky = |q: &Quality| q.loss >= 0.05 || q.jitter >= 15.0;
    let home = m.gateway.as_ref().map(shaky).unwrap_or(false);
    let value = format!("{} de ping", ms(net.ping));
    let extra = format!("Variation : {}. Pertes : {:.0} %.", ms(net.jitter), net.loss * 100.0);
    out.push(if home && wifi {
        Finding::new("net:ping", State::Advice, "Wi-Fi instable", &format!("{extra} Le signal se dégrade déjà entre le PC et la box : un câble Ethernet, ou se rapprocher de la box, règle ce problème.")).value(value)
    } else if home {
        Finding::new("net:ping", State::Advice, "Liaison instable avec la box", &format!("{extra} Le problème est entre le PC et la box : essayez un autre câble ou un autre port.")).value(value)
    } else if shaky(&net) {
        Finding::new("net:ping", State::Advice, "Connexion instable", &format!("{extra} Votre réseau à la maison répond bien : cela vient plutôt de la ligne ou du fournisseur. Redémarrez la box, puis contactez-le si cela dure.")).value(value)
    } else if net.ping >= 60.0 {
        Finding::new("net:ping", State::Info, "Connexion stable, mais lente à répondre", &format!("{extra} Un tel ping vient en général du type de ligne (ADSL, 4G, satellite), pas du PC.")).value(value)
    } else {
        Finding::new("net:ping", State::Ok, "Connexion rapide et stable", &extra).value(value)
    });
    // --- Câble ou Wi-Fi
    if let Some(l) = &m.link {
        let mb = l.speed / 1_000_000;
        let shown = if mb >= 1000 { format!("{} Gb/s", (mb as f64 / 100.0).round() / 10.0).replace('.', ",") } else { format!("{mb} Mb/s") };
        if l.kind == 6 && mb > 0 && mb <= 100 {
            out.push(Finding::new("net:link", State::Advice, "Câble limité à 100 Mb/s", "Presque toujours un câble ancien ou abîmé (il faut au moins « Cat 5e »), ou un port de box limité. Avec la fibre, vous perdez une grande partie du débit.").value(shown));
        } else if l.kind == 6 && mb > 0 {
            out.push(Finding::new("net:link", State::Ok, "Connecté par câble", "C'est le mieux pour jouer.").value(shown));
        } else if wifi {
            out.push(Finding::new("net:link", State::Info, "Connecté en Wi-Fi", "Pour les jeux en ligne, un câble Ethernet reste plus régulier.").value(shown));
        }
    }
    // --- DNS
    let best = m.others.iter().min_by(|a, b| a.1.total_cmp(&b.1));
    let named = |id: &str| DNS.iter().find(|d| d.id == id).unwrap();
    let using = m.link.as_ref().and_then(|l| DNS.iter().find(|d| l.dns.iter().any(|x| d.servers.contains(&x.as_str()))));
    let who = using.map(|d| d.name.to_string()).unwrap_or_else(|| if m.link.as_ref().map(|l| l.fixed.is_empty()).unwrap_or(true) { "celui de la box".into() } else { "personnalisé".into() });
    const WHAT: &str = "Le DNS traduit le nom d'un site en adresse : plus rapide, les pages commencent à s'afficher plus tôt. Cela ne change ni le débit, ni le ping en jeu.";
    match (m.dns, best) {
        (Some(now), Some((id, t))) if now - t >= 12.0 && *t <= now * 0.7 && using.map(|u| u.id != *id).unwrap_or(true) => {
            let d = named(id);
            out.push(
                Finding::new("net:dns", State::Advice, &format!("Un DNS plus rapide existe : {}", d.name), &format!("{WHAT} Actuel ({who}) : {}. {} : {}.", ms(now), d.name, ms(*t)))
                    .fix(Fix { id: format!("dns:{id}"), label: "Utiliser".into(), confirm: Some(format!("Vos demandes de noms de sites passeront par {} au lieu de {who}. Windows demandera une autorisation. Vous pourrez revenir en arrière ici.", d.name)) }),
            );
        }
        (Some(now), _) => out.push(Finding::new("net:dns", State::Ok, "DNS rapide", &format!("{WHAT} Actuel : {who}.")).value(ms(now))),
        (None, _) => {}
    }
    out.push(Finding::new("net:cache", State::Info, "Un site ne s'ouvre plus ?", "Vider la mémoire des adresses de Windows règle parfois le problème. Sans effet sur la vitesse.").fix(Fix { id: "dns-cache".into(), label: "Vider".into(), confirm: None }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(kind: u32, speed: u64) -> Option<Link> {
        Some(Link { index: 7, kind, speed, gateway: "192.168.1.1".into(), dns: vec!["192.168.1.1".into()], ..Default::default() })
    }
    fn base() -> Measures {
        Measures { link: link(6, 1_000_000_000), gateway: Some(Quality { ping: 0.6, jitter: 0.2, loss: 0.0 }), internet: Some(Quality { ping: 9.0, jitter: 1.0, loss: 0.0 }), dns: Some(12.0), others: vec![("cloudflare", 9.0), ("google", 14.0)] }
    }
    fn titles(m: &Measures) -> Vec<(String, State)> {
        findings(m).into_iter().filter(|f| f.id != "net:cache").map(|f| (f.title, f.state)).collect()
    }

    #[test]
    fn computes_quality() {
        let q = quality(&[Some(10.0), Some(12.0), None, Some(10.0)]).unwrap();
        assert_eq!((q.ping, q.jitter, q.loss), (10.0, 2.0, 0.25));
        assert_eq!(quality(&[None, None]), None);
    }

    #[test]
    fn explains_the_connection() {
        assert_eq!(titles(&base()), [("Connexion rapide et stable".into(), State::Ok), ("Connecté par câble".into(), State::Ok), ("DNS rapide".into(), State::Ok)]);
        let bad = Some(Quality { ping: 30.0, jitter: 25.0, loss: 0.1 });
        assert_eq!(titles(&Measures { gateway: bad, internet: bad, link: link(71, 400_000_000), ..base() })[0].0, "Wi-Fi instable");
        assert_eq!(titles(&Measures { internet: bad, ..base() })[0].0, "Connexion instable");
        assert_eq!(titles(&Measures { link: link(6, 100_000_000), ..base() })[1], ("Câble limité à 100 Mb/s".into(), State::Advice));
        assert_eq!(titles(&Measures { internet: None, ..base() }), [("Pas de réponse d'internet".into(), State::Advice)]);
        // DNS : proposé seulement si le gain est net.
        let f = findings(&Measures { dns: Some(45.0), ..base() });
        let dns = f.iter().find(|f| f.id == "net:dns").unwrap();
        assert_eq!((dns.state, dns.fix.as_ref().unwrap().id.as_str()), (State::Advice, "dns:cloudflare"));
        assert_eq!(titles(&Measures { dns: Some(20.0), ..base() })[2].1, State::Ok);
        // Déjà sur ce serveur : rien à proposer.
        let mut l = link(6, 1_000_000_000).unwrap();
        l.dns = vec!["1.1.1.1".into()];
        assert_eq!(titles(&Measures { link: Some(l), dns: Some(45.0), ..base() })[2].1, State::Ok);
    }

    #[tokio::test]
    async fn measures_a_real_server() {
        // Serveur DNS factice : renvoie la question avec le drapeau « réponse ».
        let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = s.local_addr().unwrap();
        tokio::spawn(async move {
            let mut b = [0u8; 600];
            while let Ok((n, from)) = s.recv_from(&mut b).await {
                b[2] |= 0x80;
                tokio::time::sleep(Duration::from_millis(5)).await;
                let _ = s.send_to(&b[..n], from).await;
            }
        });
        let t = dns_time(addr).await.unwrap();
        assert!((4.0..200.0).contains(&t), "{t}");
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        assert_eq!(quality(&knock(l.local_addr().unwrap(), 3).await).unwrap().loss, 0.0);
        assert_eq!(&question(1, "a.fr")[12..], [1, b'a', 2, b'f', b'r', 0, 0, 1, 0, 1]);
        #[cfg(windows)]
        assert!(echo(Ipv4Addr::LOCALHOST).is_some());
    }
}
