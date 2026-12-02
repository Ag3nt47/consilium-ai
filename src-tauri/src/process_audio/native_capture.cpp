// Process-only activation follows Microsoft's MIT-licensed ApplicationLoopback sample:
// https://github.com/microsoft/Windows-classic-samples/tree/main/Samples/ApplicationLoopback
// PCM stays in this process. There is no endpoint/desktop fallback or recording path.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <audioclient.h>
#include <audioclientactivationparams.h>
#include <mmdeviceapi.h>
#include <wrl.h>
#include <wrl/implements.h>
#include <atomic>
#include <new>
#include "native_capture.h"
using Microsoft::WRL::ComPtr;
using Microsoft::WRL::RuntimeClass;
using Microsoft::WRL::RuntimeClassFlags;
using Microsoft::WRL::ClassicCom;
using Microsoft::WRL::FtmBase;

namespace {
struct ComApartment {
    HRESULT result = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    ~ComApartment() { if (SUCCEEDED(result)) CoUninitialize(); }
};
class Activation final : public RuntimeClass<RuntimeClassFlags<ClassicCom>, FtmBase,
    IActivateAudioInterfaceCompletionHandler> {
public:
    HANDLE complete = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    HANDLE samples = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    std::atomic<HRESULT> result{E_PENDING};
    // Keep the parameter blob alive with the COM handler, including after cancellation.
    AUDIOCLIENT_ACTIVATION_PARAMS request{};
    PROPVARIANT parameters{};
    ComPtr<IAudioClient> client;
    ComPtr<IAudioCaptureClient> capture;
    explicit Activation(DWORD pid) {
        request.ActivationType = AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK;
        request.ProcessLoopbackParams.TargetProcessId = pid;
        request.ProcessLoopbackParams.ProcessLoopbackMode = PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE;
        parameters.vt = VT_BLOB;
        parameters.blob.cbSize = sizeof(request);
        parameters.blob.pBlobData = reinterpret_cast<BYTE*>(&request);
    }
    ~Activation() { capture.Reset(); client.Reset(); if (complete) CloseHandle(complete); if (samples) CloseHandle(samples); }
    STDMETHOD(ActivateCompleted)(IActivateAudioInterfaceAsyncOperation* operation) override {
        ComPtr<IUnknown> activated;
        HRESULT status = E_UNEXPECTED, activation = E_UNEXPECTED;
        status = operation->GetActivateResult(&activation, &activated);
        if (SUCCEEDED(status)) status = activation;
        if (SUCCEEDED(status)) status = activated.As(&client);
        WAVEFORMATEX pcm{};
        pcm.wFormatTag = WAVE_FORMAT_PCM;
        pcm.nChannels = 2;
        pcm.nSamplesPerSec = 44100;
        pcm.wBitsPerSample = 16;
        pcm.nBlockAlign = 4;
        pcm.nAvgBytesPerSec = pcm.nSamplesPerSec * pcm.nBlockAlign;
        if (SUCCEEDED(status)) status = client->Initialize(AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK |
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 0, 0, &pcm, nullptr);
        if (SUCCEEDED(status)) status = client->GetService(IID_PPV_ARGS(&capture));
        if (SUCCEEDED(status)) status = client->SetEventHandle(samples);
        result.store(status, std::memory_order_release);
        SetEvent(complete);
        return S_OK;
    }
};
struct StartedClient {
    IAudioClient* client;
    ~StartedClient() { if (client) client->Stop(); }
};
HRESULT capture(DWORD pid, consilium_audio_ready ready, consilium_audio_packet packet,
    consilium_audio_stopped stopped, void* context, uint32_t* stage) {
    *stage = 1;
    if (!ready || !packet || !stopped || !context || pid != GetCurrentProcessId()) return E_INVALIDARG;
    if (stopped(context)) return S_OK;
    ComApartment apartment;
    *stage = 2;
    if (FAILED(apartment.result)) return apartment.result;
    auto activation = Microsoft::WRL::Make<Activation>(pid);
    if (!activation) return E_OUTOFMEMORY;
    *stage = 3;
    if (!activation->complete || !activation->samples) {
        const auto error = GetLastError();
        return HRESULT_FROM_WIN32(error ? error : ERROR_NOT_ENOUGH_MEMORY);
    }
    ComPtr<IActivateAudioInterfaceAsyncOperation> pending;
    *stage = 4;
    auto status = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
        __uuidof(IAudioClient), &activation->parameters, activation.Get(), &pending);
    if (FAILED(status)) return status;
    const auto deadline = GetTickCount64() + 10000;
    for (;;) {
        if (stopped(context)) return S_OK;
        const auto wait = WaitForSingleObject(activation->complete, 20);
        if (wait == WAIT_OBJECT_0) break;
        *stage = 5;
        if (wait == WAIT_FAILED) return HRESULT_FROM_WIN32(GetLastError());
        if (GetTickCount64() >= deadline) return HRESULT_FROM_WIN32(ERROR_TIMEOUT);
    }
    *stage = 6;
    status = activation->result.load(std::memory_order_acquire);
    if (FAILED(status)) return status;
    if (stopped(context)) return S_OK;
    *stage = 7;
    status = activation->client->Start();
    if (FAILED(status)) return status;
    StartedClient started{activation->client.Get()};
    ready(context);
    while (!stopped(context)) {
        *stage = 8;
        const auto wait = WaitForSingleObject(activation->samples, 20);
        if (wait == WAIT_FAILED) return HRESULT_FROM_WIN32(GetLastError());
        UINT32 available = 0;
        *stage = 9;
        status = activation->capture->GetNextPacketSize(&available);
        if (FAILED(status)) return status;
        while (available && !stopped(context)) {
            BYTE* data = nullptr;
            UINT32 count = 0;
            DWORD flags = 0;
            *stage = 10;
            status = activation->capture->GetBuffer(&data, &count, &flags, nullptr, nullptr);
            if (FAILED(status)) return status;
            if (count > 262144 || (!(flags & AUDCLNT_BUFFERFLAGS_SILENT) && !data)) {
                activation->capture->ReleaseBuffer(count);
                return E_UNEXPECTED;
            }
            // This is the only PCM handoff: synchronous, borrowed until ReleaseBuffer.
            packet(reinterpret_cast<const int16_t*>(data), count, flags, context);
            *stage = 11;
            status = activation->capture->ReleaseBuffer(count);
            if (FAILED(status)) return status;
            status = activation->capture->GetNextPacketSize(&available);
            if (FAILED(status)) return status;
        }
        // A zero-frame tick clears stale visual levels when no packets arrive.
        packet(nullptr, 0, 0, context);
    }
    *stage = 0;
    return S_OK;
}
}
extern "C" int32_t __cdecl consilium_capture_own_audio(uint32_t pid,
    consilium_audio_ready ready, consilium_audio_packet packet,
    consilium_audio_stopped stopped, void* context, uint32_t* stage) noexcept {
    if (!stage) return E_POINTER;
    try { return capture(pid, ready, packet, stopped, context, stage); }
    catch (const std::bad_alloc&) { return E_OUTOFMEMORY; }
    catch (...) { return E_UNEXPECTED; }
}
