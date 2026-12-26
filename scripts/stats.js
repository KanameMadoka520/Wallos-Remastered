// Charts are a progressive enhancement to the server-rendered values table.
// Avoid creating every canvas and observer before the first viewport paints.
function mountStatsCharts(graphs, currency) {
  if (!window.Chart || window.WallosScreenshotPrivacy?.isEnabled?.()) return;
  const labels = new Map(graphs.map(graph => [graph.id, graph]));
  const formatter = new Intl.NumberFormat(navigator.language, /^[A-Z]{3}$/.test(currency)
    ? { style: 'currency', currency } : { maximumFractionDigits: 2 });
  const integer = new Intl.NumberFormat(navigator.language, { maximumFractionDigits: 0 });
  const colors = ['#7b72df', '#259b8c', '#ea9358', '#498bd4', '#d46991', '#86ac46', '#9777af', '#a16c51'];
  const shorten = (label, length = 25) => {
    const chars = Array.from(String(label));
    return chars.length <= length ? label : chars.slice(0, length-1).join('') + '…';
  };
  function render(canvas) {
    const graph = labels.get(canvas.id);
    if (!graph || !canvas.isConnected || window.Chart.getChart(canvas)) return;
    if (window.WallosScreenshotPrivacy?.isEnabled?.()) return;
    const compact = canvas.parentElement.clientWidth < 430;
    const points = graph.points;
    const {kind} = graph;
    const pie = kind === 'pie' || kind === 'budget';
    const rank = kind === 'rank';
    const line = kind === 'line';
    const format = graph.counts ? integer : formatter;
    const text = getComputedStyle(canvas.closest('.graph').querySelector('header')).color;
    const grid = document.body.classList.contains('dark') ? '#ffffff1a' : '#1f233515';
    const valueScale = {
      beginAtZero: !line,
      grid: { color: grid },
      ticks: {
        color: text,
        maxTicksLimit: compact ? 4 : 7,
        precision: graph.counts ? 0 : undefined,
        callback: value => format.format(value),
      },
    };
    const labelScale = {
      grid: { display: false },
      ticks: {
        color: text, autoSkip: !rank, maxRotation: 45, maxTicksLimit: compact ? 6 : 12,
        callback(value) {
          return shorten(this.getLabelForValue(value), compact ? 12 : 26);
        },
      },
    };
    new Chart(canvas, {
      type: line ? 'line' : kind === 'budget' ? 'doughnut' : pie ? 'pie' : 'bar',
      data: {
        labels: points.map(point => point.label),
        datasets: [{
          label: graph.title,
          data: points.map(point => point.y),
          borderWidth: line ? 2 : 0,
          borderColor: colors[0],
          backgroundColor: pie ? points.map((point, i) => point.color || colors[i % colors.length]) : colors[0],
          borderRadius: pie || line ? 0 : 5,
          maxBarThickness: 64,
          pointRadius: points.length > 50 ? 0 : 3,
          pointHitRadius: 8,
        }],
      },
      options: {
        responsive: true, maintainAspectRatio: false,
        animation: false,
        indexAxis: rank ? 'y' : 'x',
        scales: pie ? {} : rank ? {x: valueScale, y: labelScale} : {x: labelScale, y: valueScale},
        plugins: {
          legend: {
            display: pie, position: 'bottom', maxHeight: compact ? 107 : 126,
            labels: {
              color: text, usePointStyle: true, boxWidth: 9, boxHeight: 9,
              generateLabels(chart) {
                return Chart.overrides.pie.plugins.legend.labels.generateLabels(chart).map(item => {
                  const value = points[item.index];
                  item.text = shorten(value.label, compact ? 12 : 24) + ' · ' + format.format(value.y);
                  return item;
                });
              },
            },
          },
          tooltip: {
            callbacks: {
              label: context => (pie ? context.label+' · ' : '') + format.format(context.raw),
            },
          },
        },
      },
    });
  }
  const lazy = 'IntersectionObserver' in window ? new IntersectionObserver(entries => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      lazy.unobserve(entry.target);
      render(entry.target);
    }
  }, {rootMargin:'380px 0px'}) : null;
  for (const graph of graphs) {
    const canvas = document.getElementById(graph.id);
    if (canvas) lazy ? lazy.observe(canvas) : render(canvas);
  }
  if (lazy) window.addEventListener('pagehide', event => { if (!event.persisted) lazy.disconnect(); });
}

function closeSubMenus() {
    var subMenus = document.querySelectorAll('.filtermenu-submenu-content');
    subMenus.forEach(subMenu => {
        subMenu.classList.remove('is-open');
    });

}

document.addEventListener("DOMContentLoaded", function() {
    var filtermenu = document.querySelector('#filtermenu-button');
    filtermenu.addEventListener('click', function() {
        this.parentElement.querySelector('.filtermenu-content').classList.toggle('is-open');
        closeSubMenus();
    });

    document.addEventListener('click', function(e) {
        var filtermenuContent = document.querySelector('.filtermenu-content');
        if (filtermenuContent.classList.contains('is-open')) {
            var subMenus = document.querySelectorAll('.filtermenu-submenu');
            var clickedInsideSubmenu = Array.from(subMenus).some(subMenu => subMenu.contains(e.target) || subMenu === e.target);

            if (!filtermenu.contains(e.target) && !clickedInsideSubmenu) {
                closeSubMenus();
                filtermenuContent.classList.remove('is-open');
            }
        }
    });
});

function toggleSubMenu(subMenu) {
    var subMenu = document.getElementById("filter-" + subMenu);
    if (subMenu.classList.contains("is-open")) {
        closeSubMenus();
    } else {
        closeSubMenus();
        subMenu.classList.add("is-open");
    }
}

document.querySelectorAll('.filter-item').forEach(function(item) {
  item.addEventListener('click', function(e) {
    if (this.hasAttribute('data-categoryid')) {
        const categoryId = this.getAttribute('data-categoryid');
        const urlParams = new URLSearchParams(window.location.search);
        let newUrl = 'stats.php?';

        if (urlParams.get('category') === categoryId) {
            urlParams.delete('category');
        } else {
            urlParams.set('category', categoryId);
        }

        newUrl += urlParams.toString();
        window.location.href = newUrl;
    } else if (this.hasAttribute('data-memberid')) {
        const memberId = this.getAttribute('data-memberid');
        const urlParams = new URLSearchParams(window.location.search);
        let newUrl = 'stats.php?';

        if (urlParams.get('member') === memberId) {
            urlParams.delete('member');
        } else {
            urlParams.set('member', memberId);
        }

        newUrl += urlParams.toString();
        window.location.href = newUrl;
    } else if (this.hasAttribute('data-paymentid')) {
        const paymentId = this.getAttribute('data-paymentid');
        const urlParams = new URLSearchParams(window.location.search);
        let newUrl = 'stats.php?';

        if (urlParams.get('payment') === paymentId) {
            urlParams.delete('payment');
        } else {
            urlParams.set('payment', paymentId);
        }

        newUrl += urlParams.toString();
        window.location.href = newUrl;
    }
  });
});

function clearFilters() {
    window.location.href = 'stats.php';
}
