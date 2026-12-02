// The controller model and the one way to load it (the 3D view, the Skin Maker bake and its preview).
// models/steam_controller.glb is stored with EXT_meshopt_compression: every buffer view losslessly
// encoded (vertex codec v0, index sequences), no quantization and no reordering, so the decoded
// positions, normals, UVs, _CAP / _ARM and indices are byte-for-byte the source model's. Decoded with
// meshoptimizer's plain JavaScript decoder (vendor/meshopt), not its WebAssembly one, so the CSP
// needs no 'wasm-unsafe-eval'.
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { MeshoptDecoder } from "../vendor/meshopt/meshopt_decoder_reference.js";

export const MODEL_URL = "models/steam_controller.glb";

/** A GLTFLoader that can read the compressed model. */
export const modelLoader = () => new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
