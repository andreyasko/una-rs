/** "YYYY-MM-DD[ HH:MM[:SS]]" in local time. */
export const pickerDate = (dateString: string): Date => {
    const [datePart = '', timePart] = dateString.replace('Z', '').split(' ');

    // Split date and time components
    // Malformed input yields NaN parts and an Invalid Date, as before.
    const [year, month, day] = datePart.split('-').map(Number) as [number, number, number];
    const [hours = 0, minutes = 0, seconds = 0] = timePart ? timePart.split(':').map(Number) : [];

    // Create Date object (JavaScript months are 0-based)
    return new Date(year, month - 1, day, hours, minutes, seconds);
}

/**
 * The hour and minute a value says, as the time fields show them. Read from its text: the device's clock
 * skips an hour a year, and a time in another zone may fall in it.
 */
export const pickerTime = (dateString: string): [string, string] => {
    const [, hours = '00', minutes = '00'] = /^\S+ (\d{1,2}):(\d{1,2})/.exec(dateString) ?? [];
    return [hours.padStart(2, '0'), minutes.padStart(2, '0')];
};

/** The day of `date` and the time the fields show, "YYYY-MM-DD HH:MM", whatever the device's clock did that day. */
export const wallTime = (date: Date, [hours, minutes]: readonly [string, string]): string => {
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(parseInt(hours, 10) || 0)}:${pad(parseInt(minutes, 10) || 0)}`;
};
