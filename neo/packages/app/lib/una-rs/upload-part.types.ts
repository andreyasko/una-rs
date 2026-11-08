/** A picked file as a part of an upload's form, for the platform's `fetch`. */
export type UploadPart = (asset: { uri: string; mimeType?: string | null; file?: File | null }, name: string) => Promise<Blob>;
