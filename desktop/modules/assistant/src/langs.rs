//! The languages it hears and speaks: every one the voice has (`speech::VOICE`)
//! and a model understands. What each needs was tried by saying things with the
//! one and hearing them with the other.

/// Which model hears it (`speech::ear`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ear {
    English,
    /// The same, larger: `Lang::finer`.
    EnglishLarge,
    /// One model for most of Europe.
    Europe,
    Japanese,
    Korean,
    Arabic,
    Vietnamese,
    /// One for whatever has none of its own.
    Many,
}

impl Ear {
    /// Moonshine AI's models, whose licence asks that they're named.
    pub fn moonshine(self) -> bool {
        matches!(self, Ear::Japanese | Ear::Korean | Ear::Arabic | Ear::Vietnamese)
    }
}

pub struct Lang {
    pub code: &'static str,
    /// In English, for the one who answers.
    pub name: &'static str,
    /// As its speakers call it.
    pub own: &'static str,
    pub ear: Ear,
    /// To hear a voice by.
    pub hello: &'static str,
    /// All of what a yes to a waiting letter can be, and a no. Anything longer is
    /// talk.
    pub yes: &'static str,
    pub no: &'static str,
}

const fn l(code: &'static str, name: &'static str, own: &'static str, ear: Ear, hello: &'static str, yes: &'static str, no: &'static str) -> Lang {
    Lang { code, name, own, ear, hello, yes, no }
}

impl Lang {
    /// A larger model that hears this language better, where there's one to choose.
    pub fn finer(&self) -> Option<Ear> {
        (self.ear == Ear::English).then_some(Ear::EnglishLarge)
    }
    /// What hears it: the larger model if that's wanted and there is one.
    pub fn ear(&self, fine: bool) -> Ear {
        self.finer().filter(|_| fine).unwrap_or(self.ear)
    }
}

pub const LANGS: &[Lang] = &[
    l("en", "English", "English", Ear::English, "Hello. This is how I sound.", "yes|yes please|yeah|yep|sure|ok|okay|go ahead|do it|send it|yes send it|please do|send|yes do it|sure go ahead|yes add it|add it|yes move it|yes delete it|yes put it in|yes that's right|sounds good", "no|no thanks|nope|don't|don't send it|cancel|stop|never mind|not now|no don't|leave it|no leave it"),
    l("ar", "Arabic", "العربية", Ear::Arabic, "مرحبا. هكذا يبدو صوتي.", "نعم|أجل|حسنا|أرسلها|أرسله|نعم أرسلها|موافق|تفضل", "لا|لا شكرا|إلغاء|لا ترسلها|توقف|ليس الآن"),
    l("bg", "Bulgarian", "Български", Ear::Europe, "Здравейте. Така звучи гласът ми.", "да|добре|изпрати го|да изпрати го|давай|моля", "не|недей|отказ|не го изпращай|не сега"),
    l("hr", "Croatian", "Hrvatski", Ear::Europe, "Bok. Ovako zvučim.", "da|može|u redu|pošalji|da pošalji|naravno", "ne|nemoj|odustani|ne šalji|ne sada"),
    l("cs", "Czech", "Čeština", Ear::Europe, "Dobrý den. Takhle zním.", "ano|jo|dobře|pošli to|ano pošli to|jasně|prosím", "ne|neposílej to|zruš to|teď ne|nech to"),
    l("da", "Danish", "Dansk", Ear::Europe, "Hej. Sådan lyder jeg.", "ja|ja tak|okay|send den|ja send den|gør det|selvfølgelig", "nej|nej tak|lad være|send den ikke|annuller|ikke nu"),
    l("nl", "Dutch", "Nederlands", Ear::Europe, "Hallo. Zo klink ik.", "ja|ja graag|oké|ok|verstuur het|ja verstuur het|doe maar|stuur maar", "nee|nee dank je|niet doen|annuleer|niet versturen|nu niet|laat maar"),
    l("et", "Estonian", "Eesti", Ear::Europe, "Tere. Nii ma kõlan.", "jah|hästi|saada ära|jah saada ära|olgu|palun", "ei|ära saada|tühista|mitte praegu|ei aitäh"),
    l("fi", "Finnish", "Suomi", Ear::Europe, "Hei. Tältä minä kuulostan.", "kyllä|joo|okei|lähetä se|kyllä lähetä se|lähetä|selvä", "ei|ei kiitos|älä lähetä|peruuta|ei nyt"),
    l("fr", "French", "Français", Ear::Europe, "Bonjour. Voici ma voix.", "oui|oui s'il te plaît|oui s'il vous plaît|d'accord|ok|vas-y|envoie|envoie-le|oui envoie|oui envoie-le|envoyez|bien sûr", "non|non merci|annule|arrête|ne l'envoie pas|pas maintenant|laisse tomber"),
    l("de", "German", "Deutsch", Ear::Europe, "Hallo. So klinge ich.", "ja|ja bitte|ok|okay|klar|gerne|mach das|schick es ab|schick sie ab|ja schick es ab|ja schick sie ab|senden|abschicken", "nein|nein danke|nicht|abbrechen|nicht senden|nicht abschicken|lass es|jetzt nicht"),
    l("el", "Greek", "Ελληνικά", Ear::Europe, "Γεια σας. Έτσι ακούγομαι.", "ναι|εντάξει|στείλ' το|στείλε το|ναι στείλε το|βεβαίως|προχώρα", "όχι|όχι ευχαριστώ|ακύρωσέ το|μην το στείλεις|όχι τώρα"),
    l("hi", "Hindi", "हिन्दी", Ear::Many, "नमस्ते। मेरी आवाज़ ऐसी है।", "हाँ|हां|जी हाँ|जी हां|ठीक है|भेज दो|हाँ भेज दो|हां भेज दो|भेजो", "नहीं|नही|मत भेजो|रहने दो|रद्द करो|अभी नहीं"),
    l("hu", "Hungarian", "Magyar", Ear::Europe, "Jó napot. Így szól a hangom.", "igen|rendben|oké|küldd el|igen küldd el|persze|mehet", "nem|nem köszönöm|ne küldd el|mégse|most nem"),
    l("id", "Indonesian", "Bahasa Indonesia", Ear::Many, "Halo. Beginilah suara saya.", "ya|iya|oke|baik|kirim|ya kirim|kirim saja|silakan", "tidak|jangan|jangan kirim|batal|batalkan|nanti saja"),
    l("it", "Italian", "Italiano", Ear::Europe, "Ciao. Questa è la mia voce.", "sì|si|sì grazie|va bene|ok|certo|invia|invialo|inviala|sì invialo|sì inviala|mandalo|mandala|fallo", "no|no grazie|annulla|non inviarlo|non inviarla|non adesso|lascia stare"),
    l("ja", "Japanese", "日本語", Ear::Japanese, "こんにちは。こんな声です。", "はい|うん|お願い|お願いします|送って|送ってください|はい送って|はいお願いします|いいよ|いいです|オッケー", "いいえ|いや|だめ|やめて|送らないで|キャンセル|結構です|やめておく"),
    l("ko", "Korean", "한국어", Ear::Korean, "안녕하세요. 제 목소리는 이렇습니다.", "네|예|응|좋아|좋아요|보내|보내줘|보내 줘|네 보내줘|네 보내 줘|보내주세요|보내 주세요", "아니|아니요|아니오|보내지 마|보내지마|취소|취소해|나중에"),
    l("lv", "Latvian", "Latviešu", Ear::Europe, "Sveiki. Tā es izklausos.", "jā|labi|nosūti|jā nosūti|protams|lūdzu", "nē|nesūti|atcelt|ne tagad|nē paldies"),
    l("lt", "Lithuanian", "Lietuvių", Ear::Europe, "Sveiki. Štai kaip aš skambu.", "taip|gerai|siųsk|taip siųsk|išsiųsk|žinoma", "ne|nesiųsk|atšaukti|ne dabar|ne ačiū"),
    l("pl", "Polish", "Polski", Ear::Europe, "Dzień dobry. Tak brzmię.", "tak|tak proszę|dobrze|ok|okej|jasne|wyślij|wyślij to|tak wyślij|śmiało", "nie|nie dziękuję|nie wysyłaj|anuluj|nie teraz|zostaw"),
    l("pt", "Portuguese", "Português", Ear::Europe, "Olá. Esta é a minha voz.", "sim|sim por favor|está bem|tá bem|tá bom|ok|claro|envia|envie|pode enviar|sim envia|sim pode enviar|manda|pode mandar|força", "não|não obrigado|não obrigada|cancela|cancele|não envies|não envie|agora não|deixa estar|deixa"),
    l("ro", "Romanian", "Română", Ear::Europe, "Bună ziua. Așa sună vocea mea.", "da|bine|ok|trimite|trimite-l|da trimite|sigur|te rog", "nu|nu mulțumesc|nu trimite|anulează|nu acum|lasă"),
    l("ru", "Russian", "Русский", Ear::Europe, "Здравствуйте. Вот так я звучу.", "да|да пожалуйста|хорошо|ладно|окей|отправь|отправляй|да отправь|да отправляй|давай|конечно", "нет|нет спасибо|не надо|не отправляй|отмена|отмени|не сейчас"),
    l("sk", "Slovak", "Slovenčina", Ear::Europe, "Dobrý deň. Takto zniem.", "áno|hej|dobre|pošli to|áno pošli to|jasné|prosím", "nie|neposielaj to|zruš to|teraz nie|nechaj to"),
    l("sl", "Slovenian", "Slovenščina", Ear::Europe, "Pozdravljeni. Tako zvenim.", "da|ja|v redu|pošlji|da pošlji|seveda|prosim", "ne|ne pošlji|prekliči|ne zdaj|pusti"),
    l("es", "Spanish", "Español", Ear::Europe, "Hola. Así es mi voz.", "sí|si|sí por favor|vale|de acuerdo|ok|claro|envíalo|envíala|sí envíalo|sí envíala|mándalo|mándala|adelante|hazlo", "no|no gracias|cancela|no lo envíes|no la envíes|ahora no|déjalo"),
    l("sv", "Swedish", "Svenska", Ear::Europe, "Hej. Så här låter jag.", "ja|ja tack|okej|ok|skicka|skicka det|ja skicka|ja skicka det|gör det|visst", "nej|nej tack|skicka inte|avbryt|låt bli|inte nu"),
    l("tr", "Turkish", "Türkçe", Ear::Many, "Merhaba. Sesim böyle.", "evet|tamam|olur|gönder|evet gönder|tabii|lütfen", "hayır|gönderme|iptal|vazgeç|şimdi değil|hayır teşekkürler"),
    l("uk", "Ukrainian", "Українська", Ear::Europe, "Вітаю. Ось так я звучу.", "так|так будь ласка|добре|гаразд|надішли|так надішли|відправ|відправляй|давай|звісно", "ні|ні дякую|не треба|не надсилай|скасуй|не зараз"),
    l("vi", "Vietnamese", "Tiếng Việt", Ear::Vietnamese, "Xin chào. Giọng của tôi như thế này.", "có|vâng|ừ|được|đồng ý|gửi đi|có gửi đi|vâng gửi đi|gửi", "không|không cần|đừng gửi|hủy|thôi|để sau"),
];

pub fn lang(code: &str) -> &'static Lang {
    LANGS.iter().find(|l| l.code == code).unwrap_or(&LANGS[0])
}

/// The computer's own language, if it's one of these.
pub fn system() -> &'static Lang {
    let of = |s: String| {
        let code = s.split(['_', '-', '.', '@', ':']).next().unwrap_or("").to_lowercase();
        LANGS.iter().find(|l| l.code == code)
    };
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .filter(|v| !v.is_empty())
        .find_map(of)
        .unwrap_or(&LANGS[0])
}

/// What was said, for comparing: neither marks nor spaces, which some languages
/// and some of the models leave out.
fn plain(s: &str) -> String {
    tubcal_core::ask::fold(s).chars().filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation() && !"。、！？।「」・،؟’“”…".contains(*c)).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Yes,
    No,
}

impl Lang {
    /// A yes or a no to something that waits, and nothing besides. In English too,
    /// whatever the language.
    pub fn answer(&self, said: &str) -> Option<Answer> {
        let said = plain(said);
        if said.is_empty() {
            return None;
        }
        let is = |list: &str| list.split('|').any(|w| plain(w) == said);
        for l in [self, &LANGS[0]] {
            if is(l.no) {
                return Some(Answer::No);
            }
            if is(l.yes) {
                return Some(Answer::Yes);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yes_is_only_a_yes() {
        let en = lang("en");
        assert_eq!(en.answer("Yes."), Some(Answer::Yes));
        assert_eq!(en.answer("Yes, send it!"), Some(Answer::Yes));
        assert_eq!(en.answer("Don't send it."), Some(Answer::No));
        assert_eq!(en.answer("Yes, but change Friday to Saturday"), None);
        assert_eq!(en.answer("Send it to Anna instead"), None);
        assert_eq!(en.answer(""), None);
        assert_eq!(lang("pt").answer("Sim, por favor."), Some(Answer::Yes));
        assert_eq!(lang("pt").answer("Não."), Some(Answer::No));
        assert_eq!(lang("ja").answer("はい、お願いします。"), Some(Answer::Yes));
        assert_eq!(lang("ja").answer("はい。"), Some(Answer::Yes));
        assert_eq!(lang("hi").answer("हाँ।"), Some(Answer::Yes));
        assert_eq!(lang("de").answer("Okay."), Some(Answer::Yes));
    }

    #[test]
    fn no_word_is_both() {
        for l in LANGS {
            for w in l.yes.split('|').chain(l.no.split('|')) {
                assert!(!plain(w).is_empty(), "{} {w}", l.code);
            }
            assert!(l.yes.split('|').all(|y| l.no.split('|').all(|n| plain(y) != plain(n))), "{}", l.code);
            // English is listened for everywhere: it may not turn a word round
            for n in LANGS[0].no.split('|') {
                assert!(l.yes.split('|').all(|y| plain(y) != plain(n)), "{} {n}", l.code);
            }
            assert!(!l.hello.is_empty() && !l.own.is_empty());
        }
    }
}
