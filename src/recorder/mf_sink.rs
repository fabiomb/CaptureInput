use crate::config::{EncoderMode, H264Profile, RateControl, VideoCodec};
use crate::video::mf_enum::pack_u64_pair;
use std::path::Path;
use thiserror::Error;
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVEncCommonQuality, CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVGOPSize,
    ICodecAPI, IMFAttributes, IMFMediaBuffer, IMFSample, IMFSinkWriter, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE,
    MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SINK_WRITER_DISABLE_THROTTLING, MF_TRANSCODE_CONTAINERTYPE, MFAudioFormat_AAC,
    MFAudioFormat_PCM, MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFCreateSinkWriterFromURL, MFMediaType_Audio, MFMediaType_Video,
    MFTranscodeContainerType_MPEG4, MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_NV12,
    MFVideoInterlace_Progressive, eAVEncCommonRateControlMode_CBR,
    eAVEncCommonRateControlMode_Quality, eAVEncCommonRateControlMode_UnconstrainedVBR,
    eAVEncH264VProfile_Base, eAVEncH264VProfile_High, eAVEncH264VProfile_Main,
};
use windows::core::{GUID, HSTRING, Interface, VARIANT};

#[derive(Debug, Error)]
pub enum SinkError {
    #[error("Windows Media Foundation error: {0}")]
    Mf(#[from] windows::core::Error),
    #[error("Invalid video dimensions {0}x{1}")]
    InvalidVideoSize(u32, u32),
}

#[derive(Debug, Clone)]
pub struct VideoSinkConfig {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub codec: VideoCodec,
    pub encoder_mode: EncoderMode,
    pub rate_control: RateControl,
    pub bitrate_kbps: u32,
    pub quality: u32,
    pub h264_profile: H264Profile,
    pub keyframe_interval_secs: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct AudioSinkConfig {
    pub sample_rate: u32,
    pub channels: u16,
    pub bitrate_kbps: u32,
}

impl AudioSinkConfig {
    pub fn normalized(self) -> Self {
        let sample_rate = if self.sample_rate == 44100 {
            44100
        } else {
            48000
        };
        let channels = if self.channels <= 1 { 1 } else { 2 };
        let bitrate_kbps = crate::config::snap_aac_bitrate_kbps(self.bitrate_kbps);
        Self {
            sample_rate,
            channels,
            bitrate_kbps,
        }
    }

    pub fn avg_bytes_per_second(self) -> u32 {
        match self.bitrate_kbps {
            96 => 12000,
            128 => 16000,
            160 => 20000,
            _ => 24000,
        }
    }
}

pub struct MfSinkWriter {
    writer: IMFSinkWriter,
    video_stream_index: u32,
    audio_stream_index: Option<u32>,
    pub width: u32,
    pub height: u32,
    pub using_hardware: bool,
    finalized: bool,
}

impl MfSinkWriter {
    pub fn open(
        output_path: &Path,
        video: &VideoSinkConfig,
        audio: Option<AudioSinkConfig>,
    ) -> Result<Self, SinkError> {
        let w = video.width & !1;
        let h = video.height & !1;
        if w < 2 || h < 2 {
            return Err(SinkError::InvalidVideoSize(video.width, video.height));
        }
        let mut video_even = video.clone();
        video_even.width = w;
        video_even.height = h;

        let try_hw = video.encoder_mode == EncoderMode::AutoHardware;
        if try_hw {
            match Self::try_open_with_hw(output_path, &video_even, audio, true) {
                Ok(sink) => return Ok(sink),
                Err(err) => {
                    tracing::warn!(
                        "Hardware MF SinkWriter failed ({err}), falling back to Software encoder"
                    );
                }
            }
        }

        Self::try_open_with_hw(output_path, &video_even, audio, false)
    }

    fn try_open_with_hw(
        output_path: &Path,
        video: &VideoSinkConfig,
        audio: Option<AudioSinkConfig>,
        enable_hw: bool,
    ) -> Result<Self, SinkError> {
        let attrs = unsafe {
            let mut a: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut a, 3)?;
            a.ok_or_else(windows::core::Error::empty)?
        };
        unsafe {
            attrs.SetUINT32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                u32::from(enable_hw),
            )?;
            attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        }

        let url = HSTRING::from(output_path.as_os_str());
        let writer = unsafe { MFCreateSinkWriterFromURL(&url, None, &attrs)? };

        let fps_num = video.fps_num.max(1);
        let fps_den = video.fps_den.max(1);

        // Video output media type
        let out_vid_mt = unsafe { MFCreateMediaType()? };
        let codec_guid = match video.codec {
            VideoCodec::H264 => MFVideoFormat_H264,
            VideoCodec::Hevc => MFVideoFormat_HEVC,
        };
        unsafe {
            out_vid_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out_vid_mt.SetGUID(&MF_MT_SUBTYPE, &codec_guid)?;
            out_vid_mt.SetUINT32(&MF_MT_AVG_BITRATE, video.bitrate_kbps.saturating_mul(1000))?;
            out_vid_mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            out_vid_mt.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64_pair(video.width, video.height))?;
            out_vid_mt.SetUINT64(&MF_MT_FRAME_RATE, pack_u64_pair(fps_num, fps_den))?;
            out_vid_mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64_pair(1, 1))?;
            if video.codec == VideoCodec::H264 {
                let profile = match video.h264_profile {
                    H264Profile::Baseline => eAVEncH264VProfile_Base.0 as u32,
                    H264Profile::Main => eAVEncH264VProfile_Main.0 as u32,
                    H264Profile::High => eAVEncH264VProfile_High.0 as u32,
                };
                out_vid_mt.SetUINT32(&MF_MT_MPEG2_PROFILE, profile)?;
            }
        }
        let video_stream_index = unsafe { writer.AddStream(&out_vid_mt)? };

        // Video input media type (NV12)
        let in_vid_mt = unsafe { MFCreateMediaType()? };
        unsafe {
            in_vid_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            in_vid_mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            in_vid_mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            in_vid_mt.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64_pair(video.width, video.height))?;
            in_vid_mt.SetUINT64(&MF_MT_FRAME_RATE, pack_u64_pair(fps_num, fps_den))?;
            in_vid_mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64_pair(1, 1))?;
            writer.SetInputMediaType(video_stream_index, &in_vid_mt, None)?;
        }

        // Optional audio stream (AAC <- PCM i16)
        let audio_stream_index = if let Some(acfg) = audio {
            let acfg = acfg.normalized();
            let out_aud_mt = unsafe { MFCreateMediaType()? };
            unsafe {
                out_aud_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                out_aud_mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
                out_aud_mt.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                out_aud_mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, acfg.sample_rate)?;
                out_aud_mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, acfg.channels as u32)?;
                out_aud_mt.SetUINT32(
                    &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                    acfg.avg_bytes_per_second(),
                )?;
                out_aud_mt.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            }
            let a_idx = unsafe { writer.AddStream(&out_aud_mt)? };

            let in_aud_mt = unsafe { MFCreateMediaType()? };
            let block_align = (acfg.channels as u32) * 2;
            let avg_bytes = acfg.sample_rate * block_align;
            unsafe {
                in_aud_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                in_aud_mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                in_aud_mt.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                in_aud_mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, acfg.sample_rate)?;
                in_aud_mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, acfg.channels as u32)?;
                in_aud_mt.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, block_align)?;
                in_aud_mt.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, avg_bytes)?;
                writer.SetInputMediaType(a_idx, &in_aud_mt, None)?;
            }
            Some(a_idx)
        } else {
            None
        };

        // Best-effort ICodecAPI encoder tuning
        let mut raw_codec: *mut std::ffi::c_void = std::ptr::null_mut();
        if unsafe {
            writer.GetServiceForStream(
                video_stream_index,
                &GUID::zeroed(),
                &ICodecAPI::IID,
                &mut raw_codec,
            )
        }
        .is_ok()
            && !raw_codec.is_null()
        {
            let codec_api = unsafe { ICodecAPI::from_raw(raw_codec) };
            let rc_mode = match video.rate_control {
                RateControl::Cbr => eAVEncCommonRateControlMode_CBR.0 as u32,
                RateControl::Vbr => eAVEncCommonRateControlMode_UnconstrainedVBR.0 as u32,
                RateControl::Quality => eAVEncCommonRateControlMode_Quality.0 as u32,
            };
            let rc_var = VARIANT::from(rc_mode);
            let _ = unsafe { codec_api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &rc_var) };

            let q_var = VARIANT::from(video.quality.clamp(1, 100));
            let _ = unsafe { codec_api.SetValue(&CODECAPI_AVEncCommonQuality, &q_var) };

            let gop = ((fps_num as f32 / fps_den as f32).round().max(1.0) as u32)
                .saturating_mul(video.keyframe_interval_secs.max(1));
            let gop_var = VARIANT::from(gop);
            let _ = unsafe { codec_api.SetValue(&CODECAPI_AVEncMPVGOPSize, &gop_var) };
        }

        unsafe { writer.BeginWriting()? };

        Ok(Self {
            writer,
            video_stream_index,
            audio_stream_index,
            width: video.width,
            height: video.height,
            using_hardware: enable_hw,
            finalized: false,
        })
    }

    pub fn write_video_nv12(
        &mut self,
        nv12_bytes: &[u8],
        sample_time_hns: i64,
        duration_hns: i64,
    ) -> Result<(), SinkError> {
        let sample = create_sample_from_bytes(nv12_bytes, sample_time_hns, duration_hns)?;
        unsafe {
            self.writer.WriteSample(self.video_stream_index, &sample)?;
        }
        Ok(())
    }

    pub fn write_audio_pcm_i16(
        &mut self,
        pcm_samples: &[i16],
        sample_time_hns: i64,
        duration_hns: i64,
    ) -> Result<(), SinkError> {
        let Some(a_idx) = self.audio_stream_index else {
            return Ok(());
        };
        if pcm_samples.is_empty() {
            return Ok(());
        }
        let byte_slice = unsafe {
            std::slice::from_raw_parts(
                pcm_samples.as_ptr().cast::<u8>(),
                std::mem::size_of_val(pcm_samples),
            )
        };
        let sample = create_sample_from_bytes(byte_slice, sample_time_hns, duration_hns)?;
        unsafe {
            self.writer.WriteSample(a_idx, &sample)?;
        }
        Ok(())
    }

    pub fn finalize(&mut self) -> Result<(), SinkError> {
        if self.finalized {
            return Ok(());
        }
        self.finalized = true;
        unsafe {
            self.writer.Finalize()?;
        }
        Ok(())
    }
}

impl Drop for MfSinkWriter {
    fn drop(&mut self) {
        if !self.finalized {
            let _ = self.finalize();
        }
    }
}

fn create_sample_from_bytes(
    bytes: &[u8],
    sample_time_hns: i64,
    duration_hns: i64,
) -> Result<IMFSample, SinkError> {
    let buffer: IMFMediaBuffer = unsafe { MFCreateMemoryBuffer(bytes.len() as u32)? };
    let mut dst_ptr: *mut u8 = std::ptr::null_mut();
    unsafe {
        buffer.Lock(&mut dst_ptr, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst_ptr, bytes.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(bytes.len() as u32)?;
    }
    let sample: IMFSample = unsafe { MFCreateSample()? };
    unsafe {
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(sample_time_hns)?;
        sample.SetSampleDuration(duration_hns)?;
    }
    Ok(sample)
}
