<?php
// Only fixed, repository-owned artwork is inlined. The definitions stay in
// the document when the list is replaced with an AJAX fragment.
const WALLOS_CARD_ICONS = [
    'mobile-menu/clone', 'mobile-menu/delete', 'mobile-menu/renew', 'mobile-menu/edit',
    'automatic', 'manual', 'edit', 'delete', 'clone', 'renew', 'subscription', 'payment',
    'category', 'web', 'notes',
];

function wallos_icon(string $name): void
{
    $id = str_replace('/', '-', $name);
    $dimensions = $name === 'logo' ? '2146 798'
        : (in_array($name, ['manual', 'automatic'], true) || str_starts_with($name, 'mobile-menu/') ? '50 50' : '48 48');
    echo '<svg class="wallos-icon" aria-hidden="true" focusable="false" viewBox="0 0 ', $dimensions,
        '"><use href="#wallos-icon-', htmlspecialchars($id, ENT_QUOTES, 'UTF-8'), '"></use></svg>';
}

function wallos_render_icon_sprite(string $route): void
{
    $names = match ($route) {
        'subscriptions.php' => WALLOS_CARD_ICONS,
        'settings.php' => ['save', 'delete'],
        default => [],
    };
    echo '<svg width="0" height="0" aria-hidden="true" focusable="false" style="position:absolute;overflow:hidden"><defs>';
    foreach (array_merge(['logo'], $names) as $name) {
        $svg = file_get_contents(__DIR__ . '/../images/siteicons/svg/' . $name . '.php');
        if (!preg_match('/<svg\b[^>]*\bviewBox="([\d .]+)"[^>]*>(.*)<\/svg>/s', $svg, $matches)) {
            throw new RuntimeException('Invalid built-in icon');
        }
        // Retain attribution, theme classes and geometry, remove duplicate IDs.
        $contents = preg_replace('/\s+id="[^"]*"/', '', $matches[2]);
        echo '<symbol id="wallos-icon-', str_replace('/', '-', $name), '" viewBox="', $matches[1],
            '">', $contents, '</symbol>';
    }
    echo '</defs></svg>';
}
