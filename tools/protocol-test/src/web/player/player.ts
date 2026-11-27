// import DebugChannel from './channel/debug'
import ChatChannel from './channel/chat'
import ControlChannel from './channel/control'
import InputChannel from './channel/input'
import MessageChannel from './channel/message'

import Ice from './lib/ice'
import Sdp from './lib/sdp'
import Stats from './lib/stats'

import VideoComponent from './render/video'
import AudioComponent from './render/audio'

// ZeroPad protocol test: videoMode decides whether video is negotiated at all.
//   'none'   = no video m-line in the offer (does the Xbox accept that?)
//   'hidden' = video negotiated and received, but never attached to an element (never decoded)
//   'low'    = like 'hidden', but asking for the smallest, lowest-bitrate video
//   'shown'  = normal, video shown (baseline)
export type VideoMode = 'none' | 'hidden' | 'low' | 'shown'

export interface xCloudPlayerConfig {
    video_mode?: VideoMode;
    audio_mono?: boolean;
    audio_bitrate?: number;
    video_bitrate?: number;
    keyframe_interval?: number;
}
export default class xCloudPlayer {
    _peerConnection = new RTCPeerConnection({})
    _channels = {
        chat: new ChatChannel(this),
        control: new ControlChannel(this),
        input: new InputChannel(this),
        message: new MessageChannel(this),
    }

    _config:Required<xCloudPlayerConfig> = {
        video_mode: 'shown',
        audio_mono: false,
        audio_bitrate: 0,
        video_bitrate: 0,
        keyframe_interval: 5,
    }

    private _elementId: string
    private _isDestoyed = false

    private _sdpHelper = new Sdp(this)
    private _iceHelper = new Ice(this)
    private _statsHelper = new Stats(this)
    private _videoComponent: VideoComponent | undefined
    private _audioComponent: AudioComponent | undefined

    _sdpHandler: (offer: RTCSessionDescriptionInit) => void = () => {}

    // ZeroPad hooks
    onTrackReceived: (kind: string) => void = () => {}
    onTitleInfo: (content: string) => void = () => {}
    onHandshake: () => void = () => {}

    constructor(elementId:string, options:xCloudPlayerConfig = {}) {
        this._elementId = elementId
        this._config = {
            ...this._config,
            ...options,
        }

        this._peerConnection.addTransceiver('audio', { direction: 'sendrecv' })
        if(this._config.video_mode !== 'none'){
            const videoTransceiver = this._peerConnection.addTransceiver('video', { direction: 'recvonly' })
            const prefs = this._sdpHelper.getDefaultCodecPreferences()
            if(prefs.length > 0 && typeof videoTransceiver.setCodecPreferences === 'function'){
                videoTransceiver.setCodecPreferences(prefs)
            }
        }

        this._peerConnection.ontrack = (event) => {
            this.onTrackReceived(event.track.kind)

            if(event.track.kind === 'video'){
                if(this._config.video_mode === 'shown'){
                    this._videoComponent = new VideoComponent(this)
                    this._videoComponent.create(event.streams[0])
                }
                // 'hidden' / 'low': the track is received but never attached, so it is never decoded or shown.

            } else if(event.track.kind === 'audio'){
                this._audioComponent = new AudioComponent(this)
                this._audioComponent.create(event.streams[0])

            } else {
                console.log('[xPlayer] Detected an unknown stream type: ', event.track.kind)
            }
        }
    }

    getElementId(){ return this._elementId }

    onConnectionStateChange(callback: (state: string) => void) {
        this._peerConnection.onconnectionstatechange = () => {
            callback(this._peerConnection.connectionState)
        }
    }

    setChatSdpHandler(callback: (offer: RTCSessionDescriptionInit) => void) {
        this._sdpHandler = callback
    }

    createOffer() {
        return new Promise<RTCSessionDescriptionInit>((resolve, reject) => {
            this._peerConnection.createOffer({
                offerToReceiveAudio: true,
                offerToReceiveVideo: this._config.video_mode !== 'none',
            }).then((offer) => {
                const playerOffer = this._sdpHelper.setLocalSDP(offer)
                this._peerConnection.setLocalDescription(playerOffer)

                resolve(playerOffer)
            }).catch((error) => {
                reject(error)
            })
        })
    }

    setRemoteOffer(sdpRemote:string){
        const finalSdp = this._sdpHelper.setRemoteSDP(sdpRemote)
        try {
            this._peerConnection.setRemoteDescription({
                type: 'answer',
                sdp: finalSdp,
            })
        } catch(e){
            console.log('[xPlayer] setRemoteOffer() Remote SDP is not valid:', sdpRemote, e)
        }
    }

    getIceCandidates() {
        return this._iceHelper.getCandidates()
    }

    setRemoteIceCandidates(candidates:Array<any>) {
        // @TODO: Sort ipv4 and ipv6, and use best route as preference (ipv6 only etc)

        this._iceHelper.setRemoteCandidates(candidates)
    }

    getVideoElement() {
        if(this._videoComponent){
            return this._videoComponent.getElement()
        } else {
            return undefined
        }
    }

    getAudioElement() {
        if(this._audioComponent){
            return this._audioComponent.getElement()
        } else {
            return undefined
        }
    }

    toggleDebugOverlay() {
        if(this._videoComponent){
            this._videoComponent.toggleDebugOverlay()
        }
    }

    getStats() {
        return this._statsHelper
    }

    destroy() {
        if(this._isDestoyed === false){
            this._peerConnection.close()

            if(this._peerConnection.onconnectionstatechange){
                this._peerConnection.onconnectionstatechange(new Event('connectionstatechanged'))
            }
            
            for(const channel in this._channels) {
                this._channels[channel].destroy()
            }

            if(this._videoComponent){ this._videoComponent.destroy() }
            if(this._audioComponent){ this._audioComponent.destroy() }

            this._isDestoyed = true
        } else {
            console.log('Cannot destroy because the player is already destroyed.')
        }
    }
}