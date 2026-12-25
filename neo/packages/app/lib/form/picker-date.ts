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
