//! Serial, cancellable thumbnail reads on their own device connection.
use super::bridge::{ConnectTarget, DeviceEvent, UidTransport};
use super::playback_driver::PlaybackEvent;
use gstreamer::prelude::*;
use reoling::{
    CivilTime, RecordStream, RecordingFile, ReolinkClient, ReplaySpeed, ReplayUnit, VideoFrame,
    VideoType,
};
use std::time::Duration;
use tokio_stream::StreamExt;

#[derive(Clone)]
pub struct Request {
    pub session: u64,
    pub revision: u64,
    pub channel: u8,
    pub day: CivilTime,
    pub times: Vec<CivilTime>,
}

pub fn spawn(
    target: ConnectTarget,
    username: String,
    password: String,
    transport: UidTransport,
    tx: async_channel::Sender<DeviceEvent>,
) -> tokio::sync::watch::Sender<Option<Request>> {
    let (sender, mut requests) = tokio::sync::watch::channel::<Option<Request>>(None);
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("thumbnail runtime");
        runtime.block_on(async move {
            loop {
                let request = requests.borrow_and_update().clone();
                if let Some(request) = request {
                    if load(
                        &target,
                        &username,
                        &password,
                        transport,
                        &request,
                        &tx,
                        &mut requests,
                    )
                    .await
                    {
                        if requests.has_changed().is_err() {
                            break;
                        }
                        continue;
                    }
                }
                if requests.changed().await.is_err() {
                    break;
                }
            }
        });
    });
    sender
}

async fn load(
    target: &ConnectTarget,
    username: &str,
    password: &str,
    transport: UidTransport,
    request: &Request,
    tx: &async_channel::Sender<DeviceEvent>,
    requests: &mut tokio::sync::watch::Receiver<Option<Request>>,
) -> bool {
    let connecting = async {
        match target {
            ConnectTarget::Uid(uid) => match transport {
                UidTransport::Udp => ReolinkClient::connect_by_uid(uid).await,
                UidTransport::PreferTcp => ReolinkClient::connect_by_uid_prefer_tcp(uid).await,
            },
            ConnectTarget::Ip { addr, port } => ReolinkClient::connect_by_ip(*addr, *port).await,
        }
    };
    let connected = tokio::select! {
        connected = connecting => connected,
        _ = requests.changed() => return true,
    };
    let mut client = match connected {
        Ok(client) => client,
        Err(_) => {
            unavailable(request, tx).await;
            return false;
        }
    };
    let setup = async {
        client.login(username, password).await?;
        client
            .wait_for_channel_uid(request.channel, Duration::from_secs(3))
            .await;
        // Some cameras do not record a sub stream. Main is searched lazily
        // only when the requested event has no usable low-resolution preview.
        Ok::<_, reoling::Error>(
            client
                .search_day(request.channel, request.day, RecordStream::Sub)
                .await
                .unwrap_or_default(),
        )
    };
    let sub_files = tokio::select! {
        result = setup => match result {
            Ok(files) => files,
            Err(_) => {
                client.disconnect().await;
                unavailable(request, tx).await;
                return false;
            }
        },
        _ = requests.changed() => { client.disconnect().await; return true; }
    };
    let mut main_files = None;
    let mut current = request.clone();
    loop {
        let reading = async {
            for at in &current.times {
                let mut jpeg = preview_at(&mut client, &sub_files, *at).await;
                if jpeg.is_none() {
                    if main_files.is_none() {
                        main_files = Some(
                            client
                                .search_day(current.channel, current.day, RecordStream::Main)
                                .await
                                .unwrap_or_default(),
                        );
                    }
                    jpeg = preview_at(&mut client, main_files.as_deref().unwrap_or(&[]), *at).await;
                }
                let _ = tx
                    .send(DeviceEvent::Playback(PlaybackEvent::Thumbnail {
                        session: current.session,
                        revision: current.revision,
                        at: *at,
                        jpeg,
                    }))
                    .await;
            }
        };
        let cancelled = tokio::select! {
            biased;
            _ = reading => false,
            _ = requests.changed() => true,
        };
        if cancelled {
            // Dropping a stream alone does not stop its network reader.
            client.disconnect().await;
            return true;
        }
        // Keep the connection and both recording indexes for the next visible
        // card. Read pushes while idle; leaving the page cancels this session.
        let changed = tokio::select! {
            _ = requests.changed() => true,
            _ = client.wait_for_pushes() => false,
        };
        if !changed {
            client.disconnect().await;
            return false;
        }
        let next = requests.borrow_and_update().clone();
        if requests.has_changed().is_err()
            || !next
                .as_ref()
                .is_some_and(|next| same_session(&current, next))
        {
            client.disconnect().await;
            return true;
        }
        current = next.unwrap();
    }
}

fn same_session(a: &Request, b: &Request) -> bool {
    a.session == b.session && a.revision == b.revision && a.channel == b.channel && a.day == b.day
}

async fn preview_at(
    client: &mut ReolinkClient,
    files: &[RecordingFile],
    at: CivilTime,
) -> Option<Vec<u8>> {
    let (index, target) = reoling::file_for_time(files, at)?;
    // A gap must not substitute a frame from the next recording.
    if target != at {
        return None;
    }
    let result = async {
        let seek = at.add_seconds(-5).max(files[index].start);
        let mut replay = client
            .start_replay(&files[index], seek, ReplaySpeed::X1)
            .await?;
        let reading = async {
            let mut frames = Vec::new();
            let mut bytes = 0;
            while let Some(unit) = replay.units.next().await {
                if let ReplayUnit::Video(frame) = unit? {
                    if frames.is_empty() && !frame.is_keyframe {
                        continue;
                    }
                    let reached = replay
                        .progress
                        .status()
                        .position_of(frame.microseconds)
                        .is_some_and(|time| time >= at);
                    bytes += frame.data.len();
                    frames.push(frame);
                    if reached {
                        return Ok(frames);
                    }
                    if frames.len() > 600 || bytes > 32 * 1024 * 1024 {
                        return Err(reoling::Error::ReplyTimeout);
                    }
                }
            }
            Err(reoling::Error::ReplyTimeout)
        };
        tokio::time::timeout(Duration::from_secs(15), reading)
            .await
            .map_err(|_| reoling::Error::ReplyTimeout)?
    }
    .await;
    let _ = client.stop_replay().await;
    let frames = result.ok()?;
    tokio::task::spawn_blocking(move || decode(frames))
        .await
        .ok()
        .flatten()
}

async fn unavailable(request: &Request, tx: &async_channel::Sender<DeviceEvent>) {
    for at in &request.times {
        let _ = tx
            .send(DeviceEvent::Playback(PlaybackEvent::Thumbnail {
                session: request.session,
                revision: request.revision,
                at: *at,
                jpeg: None,
            }))
            .await;
    }
}

fn decode(frames: Vec<VideoFrame>) -> Option<Vec<u8>> {
    let codec = match frames.first()?.video_type {
        VideoType::H264 => "h264",
        VideoType::H265 => "h265",
    };
    let pipeline = gstreamer::parse::launch(&format!(
        "appsrc name=input ! {codec}parse ! avdec_{codec} ! videoconvert ! videoscale add-borders=false ! video/x-raw,width=240,pixel-aspect-ratio=1/1 ! jpegenc ! appsink name=output sync=false max-buffers=1 drop=true wait-on-eos=false"
    )).ok()?.downcast::<gstreamer::Pipeline>().ok()?;
    let result = (|| {
        let input = pipeline
            .by_name("input")?
            .downcast::<gstreamer_app::AppSrc>()
            .ok()?;
        let output = pipeline
            .by_name("output")?
            .downcast::<gstreamer_app::AppSink>()
            .ok()?;
        input.set_caps(Some(
            &gstreamer::Caps::builder(&format!("video/x-{codec}"))
                .field("stream-format", "byte-stream")
                .field("alignment", "au")
                .build(),
        ));
        pipeline.set_state(gstreamer::State::Playing).ok()?;
        for frame in frames {
            input
                .push_buffer(gstreamer::Buffer::from_mut_slice(frame.data))
                .ok()?;
        }
        input.end_of_stream().ok()?;
        let message = pipeline.bus()?.timed_pop_filtered(
            gstreamer::ClockTime::from_seconds(3),
            &[gstreamer::MessageType::Eos, gstreamer::MessageType::Error],
        )?;
        if matches!(message.view(), gstreamer::MessageView::Error(_)) {
            return None;
        }
        let sample = output.try_pull_sample(gstreamer::ClockTime::from_seconds(3))?;
        let bytes = sample.buffer()?.map_readable().ok()?.as_slice().to_vec();
        Some(bytes)
    })();
    let _ = pipeline.set_state(gstreamer::State::Null);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk4::gdk_pixbuf::prelude::PixbufLoaderExt;

    #[test]
    fn thumbnail_decodes_the_target_frame_after_the_keyframe() {
        gstreamer::init().unwrap();
        let pipeline = gstreamer::parse::launch(
            "appsrc name=input ! h264parse ! video/x-h264,stream-format=byte-stream,alignment=au ! appsink name=output sync=false"
        ).unwrap().downcast::<gstreamer::Pipeline>().unwrap();
        let sink = pipeline
            .by_name("output")
            .unwrap()
            .downcast::<gstreamer_app::AppSink>()
            .unwrap();
        pipeline.set_state(gstreamer::State::Playing).unwrap();
        let input = pipeline
            .by_name("input")
            .unwrap()
            .downcast::<gstreamer_app::AppSrc>()
            .unwrap();
        // Two frames encoded with libx264: black I-frame, white P-frame.
        input
            .push_buffer(gstreamer::Buffer::from_slice(
                include_bytes!("testdata/event-thumbnail.h264").as_slice(),
            ))
            .unwrap();
        input.end_of_stream().unwrap();
        let mut frames = Vec::new();
        for _ in 0..2 {
            let sample = sink
                .try_pull_sample(gstreamer::ClockTime::from_seconds(5))
                .unwrap();
            let buffer = sample.buffer().unwrap();
            frames.push(VideoFrame {
                video_type: VideoType::H264,
                is_keyframe: !buffer.flags().contains(gstreamer::BufferFlags::DELTA_UNIT),
                microseconds: 0,
                data: buffer.map_readable().unwrap().as_slice().to_vec(),
            });
        }
        pipeline.set_state(gstreamer::State::Null).unwrap();
        assert!(frames[0].is_keyframe);
        assert!(!frames[1].is_keyframe);
        let first = decode(vec![frames[0].clone()]).unwrap();
        let target = decode(frames).unwrap();
        let brightness = |jpeg: &[u8]| {
            let loader = gtk4::gdk_pixbuf::PixbufLoader::with_type("jpeg").unwrap();
            loader.write(jpeg).unwrap();
            loader.close().unwrap();
            let image = loader.pixbuf().unwrap();
            assert_eq!((image.width(), image.height()), (240, 135));
            i32::from(image.read_pixel_bytes().as_ref()[0])
        };
        assert!((brightness(&first) - brightness(&target)).abs() > 200);
        assert!(decode(Vec::new()).is_none());
    }
}
