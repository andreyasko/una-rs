/** Web: the picked `File`, or the picker's blob URL read into a `Blob`. */
import type { UploadPart } from './upload-part.types';

export const uploadPart: UploadPart = async (asset) => asset.file ?? (await (await fetch(asset.uri)).blob());
