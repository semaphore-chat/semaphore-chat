// Semaphore patch: a Media Foundation H.264 encoder (Windows only).
//
// One IMFTransform encodes one simulcast layer; the SimulcastEncoderAdapter
// creates up to three of them. The MFT is activated in InitEncode (never when
// a call starts), fed NV12 through libyuv, and released with the encoder. See
// src/mediafoundation/mediafoundation_common.h and PATCHES.md.

#ifndef MEDIAFOUNDATION_MEDIAFOUNDATION_H264_ENCODER_H_
#define MEDIAFOUNDATION_MEDIAFOUNDATION_H264_ENCODER_H_

#include <cstddef>
#include <cstdint>
#include <deque>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "api/environment/environment.h"
#include "api/video/encoded_image.h"
#include "api/video/i420_buffer.h"
#include "api/video/video_frame.h"
#include "api/video_codecs/sdp_video_format.h"
#include "api/video_codecs/video_encoder.h"
#include "common_video/h264/h264_bitstream_parser.h"
#include "modules/video_coding/codecs/h264/include/h264.h"
#include "modules/video_coding/include/video_codec_interface.h"

// ComPtr<T> members need the SDK's header definitions, not just forward
// declarations: ComPtr's destructor and special members instantiate in every
// translation unit that destroys this object.
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
// clang-format off
#include <d3d11.h>
#include <mfobjects.h>
#include <mftransform.h>
#include <wrl/client.h>
// clang-format on

namespace livekit_ffi {
namespace mediafoundation {
struct EncoderChoice;
}  // namespace mediafoundation
}  // namespace livekit_ffi

namespace webrtc {

class MediaFoundationH264Encoder : public VideoEncoder {
 public:
  MediaFoundationH264Encoder(const webrtc::Environment& env,
                             const SdpVideoFormat& format);
  ~MediaFoundationH264Encoder() override;

  int32_t InitEncode(const VideoCodec* codec_settings,
                     const Settings& settings) override;

  int32_t RegisterEncodeCompleteCallback(
      EncodedImageCallback* callback) override;

  int32_t Release() override;

  int32_t Encode(const VideoFrame& frame,
                 const std::vector<VideoFrameType>* frame_types) override;

  void SetRates(const RateControlParameters& rc_parameters) override;

  EncoderInfo GetEncoderInfo() const override;

 private:
  struct LayerConfig {
    int width = 0;
    int height = 0;
    bool sending = true;
    bool key_frame_request = false;
    float max_frame_rate = 0;
    uint32_t target_bps = 0;
    bool frame_dropping_on = false;

    void SetStreamState(bool send_stream);
  };

  /// Logs `detail` at LS_ERROR with this MFT's kind and name, records it as
  /// the process-wide last error and returns the full text.
  std::string Failed(const std::string& detail);
  std::string Failed(const std::string& step, HRESULT hr);
  std::string MftDescription() const;

  bool InitializeTransform(const VideoCodec& codec, std::string* error);
  /// Tries every enumerated MFT in order (each hardware one on its own adapter,
  /// then software), or only the software ones. A failed attempt leaves nothing
  /// behind for the next, and is logged with the MFT and adapter it used.
  bool TryInitialize(const VideoCodec& codec,
                     bool include_hardware,
                     std::string* error);
  /// Sets the whole pipeline up with one enumerated MFT.
  bool TryCandidate(const livekit_ffi::mediafoundation::EncoderChoice& choice,
                    const VideoCodec& codec,
                    std::string* error);
  /// Hardware failed in InitEncode or within the first frames of Encode:
  /// tears the pipeline down and starts the software MFT in its place.
  bool FallBackToSoftware(const std::string& reason, std::string* error);
  /// Drops the transform, devices and buffers, keeping COM and `codec_`.
  void ResetPipeline();
  bool SubmitFrame(const webrtc::VideoFrame& frame,
                   const webrtc::I420BufferInterface& buffer,
                   bool keyframe,
                   std::string* error);
  bool PumpAsyncForOutput(std::string* error);
  bool WaitForNeedInput(std::string* error);
  bool NextEvent(Microsoft::WRL::ComPtr<IMFMediaEvent>* event,
                 uint32_t timeout_ms,
                 std::string* error);
  bool ProcessOutputs(std::string* error);
  // 1: a frame was delivered, 0: the MFT needs more input, -1: error.
  int ProcessOneOutput(std::string* error);
  // Sends MFT_MESSAGE_COMMAND_DRAIN and takes what the MFT still holds: an
  // encoder (the software one included) may keep a few frames back, and the
  // last input frames would otherwise be lost.
  void FlushOutputs();
  void DrainOutputs();
  void DeliverOutput(const uint8_t* data,
                     size_t size,
                     uint32_t rtp_timestamp,
                     bool keyframe);
  bool SetForceKeyFrame(bool keyframe);
  std::vector<uint8_t> WithParameterSets(const uint8_t* data, size_t size);
  void RememberParameterSets(const uint8_t* data, size_t size);

  const webrtc::Environment& env_;
  EncodedImageCallback* encoded_image_callback_ = nullptr;

  Microsoft::WRL::ComPtr<IMFTransform> transform_;
  Microsoft::WRL::ComPtr<IMFMediaEventGenerator> events_;
  Microsoft::WRL::ComPtr<IMFDXGIDeviceManager> device_manager_;
  Microsoft::WRL::ComPtr<ID3D11Device> d3d_device_;
  Microsoft::WRL::ComPtr<ID3D11DeviceContext> d3d_context_;
  // Input buffers are reused in a ring: an asynchronous MFT may still hold the
  // previous frame's sample while the next one is submitted.
  std::vector<Microsoft::WRL::ComPtr<ID3D11Texture2D>> d3d_textures_;
  std::vector<Microsoft::WRL::ComPtr<IMFMediaBuffer>> memory_buffers_;
  size_t next_input_ = 0;
  // What SubmitFrame converts into: NV12 normally, I420 when the MFT rejected
  // NV12. `input_buffer_size_` is at least the MFT's GetInputStreamInfo size.
  bool input_is_nv12_ = true;
  size_t input_buffer_size_ = 0;
  // The first sample of a stream is a discontinuity: it starts a fresh
  // sequence, not a continuation of whatever the MFT encoded before.
  bool first_sample_ = true;

  /// Encode calls since InitEncode, for the first-frames fallback.
  uint32_t encode_calls_ = 0;
  bool async_ = false;
  bool d3d_ = false;
  bool hardware_ = false;
  bool streaming_ = false;
  bool input_ready_ = false;
  bool com_initialized_ = false;
  bool com_should_uninitialize_ = false;
  uint32_t com_thread_ = 0;

  std::string mft_name_;
  VideoCodec codec_;
  // The level the SDP negotiated, as an SPS level_idc, and the one InitEncode
  // chose for the output media type (Semaphore patch).
  uint32_t negotiated_level_idc_ = 0;
  uint32_t level_idc_ = 0;
  LayerConfig configuration_;
  EncodedImage encoded_image_;
  H264PacketizationMode packetization_mode_;
  webrtc::H264BitstreamParser h264_bitstream_parser_;

  std::vector<uint8_t> nv12_;
  // The parameter sets from the last keyframe, to repeat before an IDR that
  // the MFT did not prefix.
  std::vector<uint8_t> parameter_sets_;
  // One entry per submitted frame, so a delayed output keeps its timestamp.
  std::deque<std::pair<uint32_t, bool>> pending_frames_;
  size_t output_buffer_size_ = 0;
};

}  // namespace webrtc

#endif  // MEDIAFOUNDATION_MEDIAFOUNDATION_H264_ENCODER_H_
