export const Home = () => (
    <div>
        <button type="button" class="button primary send">Send</button>
        <button type="button" class="button ghost icon" aria-label="Close">
            <svg aria-hidden="true" />
        </button>
        <label class="button ghost icon">
            <span class="visually-hidden">Attach</span>
            <input type="file" class="visually-hidden" />
        </label>
        <input type="checkbox" />
        <input class="ui-input" />
        <Menu triggerClass="button ghost icon small" label="More" />
    </div>
);
