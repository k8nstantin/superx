//! Proves 1 and 2 of specs/dashboard/631_dashboard.xml: captured lines read
//! back, each once, whole and in order, every call counted and under a limit.

use std::future::{pending, Future};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use superx_jeffe::value::{Error, Number, Object, RecordId, Uuid, Value};
use superx_jeffe::{
    Answer, Call, Directory, Failure, Given, Kernel, KernelError, Limits, Line, LineDatabase,
    LineHead, LineStore, LineText, Lines, NamedSession, NewEvent, Outcome, Pushed, Reached, Reader,
};
use surrealdb::engine::any::Any;
use surrealdb::Surreal;

use crate::common::{
    at, database, kernel_on, limits, named_database, object, place, server, session_name, text,
    transcript, Transcript, AGENT, LINE_TEXT, MODULE,
};

/// What the seam of a test does with the calls.
#[derive(Clone, Copy)]
enum Act {
    Through,
    /// They are never answered.
    Hold,
    Fail,
}

/// A seam in front of the real one: it counts the calls, and holds or fails
/// them when it is told so.
#[derive(Clone)]
struct Counted {
    inner: Arc<dyn LineStore>,
    calls: Arc<Mutex<Vec<&'static str>>>,
    act: Arc<Mutex<Act>>,
}

impl Counted {
    fn before(db: &Surreal<Any>) -> Self {
        Self {
            inner: Arc::new(LineDatabase::from_db(db.clone())),
            calls: Arc::default(),
            act: Arc::new(Mutex::new(Act::Through)),
        }
    }

    fn counted(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.calls.lock().unwrap())
    }

    fn acts_with(&self, act: Act) {
        *self.act.lock().unwrap() = act;
    }

    async fn pass<T>(
        &self,
        call: &'static str,
        real: impl Future<Output = Answer<T>> + Send,
    ) -> Answer<T> {
        self.calls.lock().unwrap().push(call);
        let act = *self.act.lock().unwrap();
        match act {
            Act::Through => real.await,
            Act::Hold => pending().await,
            Act::Fail => Err(Failure::Refused(Box::new(Error::internal(
                "the seam refuses it".into(),
            )))),
        }
    }
}

#[async_trait]
impl LineStore for Counted {
    async fn connect(&self) -> Answer<Arc<dyn LineStore>> {
        let inner = self.pass("connect", self.inner.connect()).await?;
        Ok(Arc::new(Self {
            inner,
            ..self.clone()
        }))
    }
    async fn heads(&self, lines: Lines, after: Uuid, limit: u32) -> Answer<Vec<LineHead>> {
        self.pass("heads", self.inner.heads(lines, after, limit))
            .await
    }
    async fn texts(&self, lines: Lines, ids: Vec<RecordId>) -> Answer<Vec<LineText>> {
        self.pass("texts", self.inner.texts(lines, ids)).await
    }
    async fn sessions(
        &self,
        attribute: RecordId,
        after: Uuid,
        limit: u32,
    ) -> Answer<Vec<NamedSession>> {
        self.pass("sessions", self.inner.sessions(attribute, after, limit))
            .await
    }
}

fn nil() -> Uuid {
    Uuid::from(uuid::Uuid::nil())
}

fn pages_of_seven() -> Limits {
    limits(Given {
        page_rows: Some(7),
        read_items: Some(5),
        ..Given::default()
    })
}

/// An event of the transcript's session.
fn event(on: &Transcript, payload: Object) -> Line {
    Line::Event(NewEvent {
        event: "transcript_event".into(),
        payload,
        subject: Some(on.session.clone()),
        agent: Some(on.agent.clone()),
    })
}

async fn write(kernel: &Kernel, on: &Transcript, lines: Vec<Line>) {
    let mut batch = kernel.batch(&on.session, &on.cursor_type, Reached::default());
    for line in lines {
        assert!(matches!(batch.push(line), Pushed::Taken));
    }
    batch.reached(at(1));
    kernel.write(&batch).await.unwrap();
}

/// Every head there is, page by page.
async fn every_head(reader: &Reader, lines: Lines) -> Vec<LineHead> {
    let mut all: Vec<LineHead> = Vec::new();
    loop {
        let after = all.last().map_or_else(nil, |head| head.id);
        let page = reader.heads(lines, after).await.unwrap();
        let full = reader.is_full(page.len());
        all.extend(page);
        if !full {
            return all;
        }
    }
}

async fn every_text(reader: &Reader, lines: Lines, heads: &[LineHead]) -> Vec<LineText> {
    let mut all = Vec::new();
    for some in heads.chunks(reader.most_texts()) {
        let ids: Vec<Uuid> = some.iter().map(|head| head.id).collect();
        all.extend(reader.texts(lines, &ids).await.unwrap());
    }
    all
}

#[tokio::test]
async fn every_message_is_read_once_whole_and_in_order_over_many_pages() {
    let db = database().await;
    let kernel = kernel_on(&db, pages_of_seven()).await;
    let on = transcript(&kernel).await;
    // 21 rows: three full pages, then one that is empty.
    let written: Vec<Option<String>> = (0..21_usize)
        .map(|n| match n {
            5 => None,
            6 => Some(String::new()),
            _ => Some(format!("{LINE_TEXT} é😀 {}", "x".repeat(n * 100))),
        })
        .collect();
    let lines = written
        .iter()
        .zip(1..)
        .map(|(text, seq)| {
            let mut message = on.message(seq);
            message.raw_text.clone_from(text);
            Line::Message(message)
        })
        .collect();
    write(&kernel, &on, lines).await;

    let store = Counted::before(&db);
    let reader = Reader::over(&kernel, Arc::new(store.clone()))
        .await
        .unwrap();
    let heads = every_head(&reader, Lines::Message).await;
    assert_eq!(store.counted(), ["heads"; 4]);
    assert!(heads.windows(2).all(|two| two[0].id < two[1].id));
    let with_text = heads.iter().zip(&written);
    let with_text = with_text.filter_map(|(head, text)| Some((head.chars, text.as_ref()?)));
    for (chars, text) in with_text {
        assert_eq!(chars, text.chars().count() as u64, "characters, not bytes");
    }
    assert!(heads
        .iter()
        .all(|head| head.event.is_none() && head.kind.is_none()));

    let texts = every_text(&reader, Lines::Message, &heads).await;
    assert_eq!(store.counted(), ["texts"; 5], "five rows a call");
    assert!(texts
        .iter()
        .map(|line| line.id)
        .eq(heads.iter().map(|h| h.id)));
    assert!(texts.iter().map(|line| &line.text).eq(&written));
    assert!(texts
        .iter()
        .all(|line| line.session == Some(on.session.clone())
            && line.role.as_deref() == Some("user")
            && line.event.is_none()
            && line.key.is_none()));
    // What the one without a text holds instead.
    assert!(texts
        .iter()
        .all(|line| line.instead.is_some() == line.text.is_none()));
    let Some(Value::Object(instead)) = &texts[5].instead else {
        panic!("a message without a text gives nothing")
    };
    let message = on.message(6);
    assert_eq!(instead.get("content"), Some(&text(&message.content)));
    assert_eq!(instead.get("raw"), message.raw.map(Value::Object).as_ref());
    assert_eq!(instead.get("seq"), Some(&Value::Number(6.into())));
    assert!(heads[5].chars >= message.content.len() as u64);
}

#[tokio::test]
async fn an_event_says_what_kind_it_is_and_whose() {
    let db = database().await;
    let kernel = kernel_on(&db, pages_of_seven()).await;
    let on = transcript(&kernel).await;
    let whole = object(&[
        ("kind", text("system")),
        ("session", text("s1")),
        ("raw_text", text(LINE_TEXT)),
    ]);
    write(
        &kernel,
        &on,
        vec![
            event(&on, whole),
            event(&on, object(&[("other", text("x"))])),
        ],
    )
    .await;
    let reader = Reader::over(&kernel, Arc::new(LineDatabase::from_db(db)))
        .await
        .unwrap();
    // Besides what the kernel wrote of its own: the session found.
    let heads: Vec<LineHead> = every_head(&reader, Lines::Event)
        .await
        .into_iter()
        .filter(|head| head.event.as_deref() == Some("transcript_event"))
        .collect();
    assert_eq!(heads.len(), 2);
    assert_eq!(heads[0].kind.as_deref(), Some("system"));
    assert_eq!(heads[0].chars, LINE_TEXT.len() as u64);
    assert!(heads[1].kind.is_none() && heads[1].chars > 0);
    let texts = every_text(&reader, Lines::Event, &heads).await;
    assert_eq!(texts[0].text.as_deref(), Some(LINE_TEXT));
    assert_eq!(texts[0].key.as_deref(), Some("s1"));
    assert_eq!(texts[0].session, Some(on.session));
    assert!(texts[0].instead.is_none());
    assert!(texts
        .iter()
        .all(|line| line.event.as_deref() == Some("transcript_event")));
    assert!(texts[1].text.is_none() && texts[1].key.is_none() && texts[1].kind.is_none());
    let instead = Value::Object(object(&[("other", text("x"))]));
    assert_eq!(texts[1].instead, Some(instead));
}

/// A file kept beside a transcript, as the contract of the adapters has it.
fn side_file(content: Value) -> Object {
    let modified = Value::Datetime(DateTime::<Utc>::UNIX_EPOCH.into());
    let line = object(&[
        ("type", text("file")),
        ("path", text("tool-results/a.txt")),
        ("bytes", Value::Number(4.into())),
        ("modified", modified),
        ("content", content),
    ]);
    object(&[
        ("kind", text("file")),
        ("session", text("s1")),
        ("file", text("/p/tool-results/a.txt")),
        ("line", Value::Object(line)),
    ])
}

#[tokio::test]
async fn a_row_without_a_text_gives_all_it_holds_and_its_size_bounds_it() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let on = transcript(&kernel).await;
    let every_byte: Vec<u8> = (0..=u8::MAX).cycle().take(5_000).collect();
    // Each with the characters it has, a byte counted as one.
    let contents = [
        (text(""), 0),
        (text("'\"\\\n\r\0\u{7f}\u{2028} é😀"), 11),
        (text(&"é😀\n".repeat(20_000)), 60_000),
        (Value::Bytes(every_byte.into()), 5_000),
        (Value::Null, 0),
    ];
    let payloads: Vec<Object> = contents
        .iter()
        .map(|(content, _)| side_file(content.clone()))
        .collect();
    let lines = payloads.iter().map(|payload| event(&on, payload.clone()));
    write(&kernel, &on, lines.collect()).await;
    let reader = Reader::over(&kernel, Arc::new(LineDatabase::from_db(db)))
        .await
        .unwrap();
    let mut heads = every_head(&reader, Lines::Event).await;
    heads.retain(|head| head.kind.as_deref() == Some("file"));
    assert_eq!(heads.len(), contents.len());
    for (head, (_, least)) in heads.iter().zip(&contents) {
        assert!(head.chars >= *least, "{} for {least}", head.chars);
    }
    let texts = every_text(&reader, Lines::Event, &heads).await;
    for (line, payload) in texts.iter().zip(payloads) {
        assert!(line.text.is_none());
        assert_eq!(line.key.as_deref(), Some("s1"));
        assert!(line.instead == Some(Value::Object(payload)), "whole");
    }
}

#[test]
fn the_first_id_of_a_time_parts_what_was_made_before_it_from_the_rest() {
    let millis = 1_766_750_000_123_u64;
    let when = |millis: u64| {
        DateTime::<Utc>::from_timestamp_millis(i64::try_from(millis).unwrap()).unwrap()
    };
    let id = |millis, fill: u8| {
        Uuid::from(uuid::Builder::from_unix_timestamp_millis(millis, &[fill; 10]).into_uuid())
    };
    let first = Reader::first_id_at(when(millis) + Duration::from_micros(400));
    assert!(first < id(millis, 0), "the smallest there can be");
    assert!(first >= id(millis - 1, u8::MAX), "none of the one before");
    assert_eq!(Reader::first_id_at(DateTime::UNIX_EPOCH), nil());
    assert_eq!(Reader::first_id_at(DateTime::<Utc>::MIN_UTC), nil());
}

#[tokio::test]
async fn every_name_of_a_session_is_read_and_then_only_the_new_ones() {
    let db = database().await;
    let kernel = kernel_on(&db, pages_of_seven()).await;
    let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    directory.register(&kernel).await.unwrap();
    let names: Vec<_> = (0..16).map(|n| session_name(&format!("p{n}"))).collect();
    let entities = directory.sessions(&kernel, &names).await.unwrap();
    let store = Counted::before(&db);
    let reader = Reader::over(&kernel, Arc::new(store.clone()))
        .await
        .unwrap();
    let named = reader.sessions(nil()).await.unwrap();
    assert_eq!(store.counted(), ["sessions"; 3], "16 rows, seven a page");
    let said: Vec<_> = named
        .iter()
        .map(|n| (n.name.clone(), n.entity.clone()))
        .collect();
    let expected: Vec<_> = entities
        .into_iter()
        .enumerate()
        .map(|(n, entity)| (format!("{}/p{n}", AGENT.agent), entity))
        .collect();
    assert_eq!(said, expected);

    let last = named.last().unwrap().id;
    assert!(reader.sessions(last).await.unwrap().is_empty());
    directory
        .sessions(&kernel, &[session_name("new")])
        .await
        .unwrap();
    let new = reader.sessions(last).await.unwrap();
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].name, format!("{}/new", AGENT.agent));
}

#[tokio::test]
async fn a_question_for_too_many_or_for_none_makes_no_call() {
    let db = database().await;
    let kernel = kernel_on(&db, pages_of_seven()).await;
    let store = Counted::before(&db);
    let reader = Reader::over(&kernel, Arc::new(store.clone()))
        .await
        .unwrap();
    let error = reader
        .texts(Lines::Message, &[nil(); 6])
        .await
        .err()
        .unwrap();
    assert!(matches!(error, KernelError::WrongShape { .. }), "{error}");
    assert!(reader.texts(Lines::Message, &[]).await.unwrap().is_empty());
    assert!(store.counted().is_empty());
    // One that is not there has no row.
    assert!(reader
        .texts(Lines::Event, &[nil()])
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn a_call_that_is_never_answered_ends_at_its_limit_and_another_socket_goes_on() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let on = transcript(&kernel).await;
    kernel.write(&on.batch(&kernel, 3)).await.unwrap();
    let store = Counted::before(&db);
    let reader = Reader::over(&kernel, Arc::new(store.clone()))
        .await
        .unwrap();
    store.acts_with(Act::Hold);
    tokio::time::pause();
    let ended = [
        (Call::Heads, reader.heads(Lines::Message, nil()).await.err()),
        (
            Call::Texts,
            reader.texts(Lines::Message, &[nil()]).await.err(),
        ),
        (Call::SessionNames, reader.sessions(nil()).await.err()),
        (Call::Connect, reader.again().await.err()),
    ];
    tokio::time::resume();
    for (expected, error) in ended {
        let Some(KernelError::Call { call, failure, .. }) = error else {
            panic!("{expected} was answered")
        };
        assert_eq!(call, expected);
        assert!(matches!(failure, Failure::TimedOut { after } if after == Duration::from_secs(10)));
        assert_eq!(failure.outcome(), Outcome::NotKnown);
    }
    store.acts_with(Act::Through);
    let again = reader.again().await.unwrap();
    assert_eq!(every_head(&again, Lines::Message).await.len(), 3);
}

#[tokio::test]
async fn a_call_that_fails_says_so_and_never_answers_with_nothing() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let store = Counted::before(&db);
    let reader = Reader::over(&kernel, Arc::new(store.clone()))
        .await
        .unwrap();
    store.acts_with(Act::Fail);
    let ended = [
        reader.heads(Lines::Event, nil()).await.err(),
        reader.texts(Lines::Event, &[nil()]).await.err(),
        reader.sessions(nil()).await.err(),
        reader.again().await.err(),
    ];
    for error in ended {
        let error = error.expect("a failure");
        assert_eq!(error.outcome(), Some(Outcome::NotDone));
        assert!(error.to_string().contains("the seam refuses it"), "{error}");
    }
    assert_eq!(store.counted().len(), 4, "nothing is tried again");
}

#[tokio::test]
async fn a_row_of_the_wrong_shape_is_an_error_that_names_it_and_not_what_it_holds() {
    let db = database().await;
    let kernel = kernel_on(&db, Limits::default()).await;
    let on = transcript(&kernel).await;
    let odd = object(&[
        ("kind", Value::Number(Number::from(8_675_309))),
        ("raw_text", text(LINE_TEXT)),
    ]);
    write(&kernel, &on, vec![event(&on, odd)]).await;
    let reader = Reader::over(&kernel, Arc::new(LineDatabase::from_db(db)))
        .await
        .unwrap();
    let error = reader.heads(Lines::Event, nil()).await.unwrap_err();
    let said = error.to_string();
    assert!(
        said.contains("telemetry_stream:") && said.contains("kind"),
        "{said}"
    );
    assert!(
        !said.contains("8675309") && !said.contains(LINE_TEXT),
        "{said}"
    );
    assert!(error.failure().is_some_and(Failure::is_final));
}

#[tokio::test]
async fn without_the_kernels_types_there_is_no_reader() {
    let db = database().await;
    let kernel = Kernel::from_db(db.clone(), Limits::default())
        .await
        .unwrap();
    let store = Arc::new(LineDatabase::from_db(db));
    let error = Reader::over(&kernel, store).await.err().unwrap();
    assert!(matches!(error, KernelError::UnknownType { .. }), "{error}");
}

#[tokio::test]
async fn on_a_scratch_server_a_reader_opens_its_own_socket_and_another() {
    if server().is_none() {
        return;
    }
    let (_db, name) = named_database().await;
    let kernel = Kernel::connect(place(&name), Limits::default())
        .await
        .unwrap();
    kernel.seed_types(&[]).await.unwrap();
    let on = transcript(&kernel).await;
    kernel.write(&on.batch(&kernel, 500)).await.unwrap();
    let reader = Reader::open(&kernel, place(&name)).await.unwrap();
    drop(kernel);
    assert_eq!(every_head(&reader, Lines::Message).await.len(), 500);
    let again = reader.again().await.unwrap();
    drop(reader);
    let heads = every_head(&again, Lines::Message).await;
    let texts = every_text(&again, Lines::Message, &heads).await;
    assert!(texts
        .iter()
        .zip(1..)
        .all(|(line, seq)| line.text == on.message(seq).raw_text));
}
