import 'dart:async';
import 'dart:developer' as developer;
import 'dart:math';

import 'package:dependencies_module/dependencies_module.dart'
    show OperacoesEmCurso;
import 'package:flutter/foundation.dart';

import 'update_checker.dart';

/// De quanto em quanto tempo o app aberto pergunta ao servidor qual é a última
/// versão publicada. A resposta é um texto curto, com cache de 60 s no
/// `control_plane`: mil apps abertos custam mil leituras de memória a cada
/// 5 min, e o `releases_server` recebe uma por minuto.
const kIntervaloDoVigia = Duration(minutes: 5);

/// Sem resposta do servidor (sem sessão, servidor velho, rede), a cada quantos
/// tiques o vigia pergunta direto ao feed do Velopack. 6 × 5 min = 30 min.
const kTiquesAteConsultarOFeed = 6;

/// Depois de uma falha, o vigia espera 1, 2, 4… tiques antes de tentar de
/// novo, até este teto (12 × 5 min = 1 h). Um download que falha não pode
/// virar 45 MB a cada 5 min.
const kTetoDaEspera = 12;

/// Depois de "Depois", em quanto tempo o aviso volta.
const kIntervaloDoLembrete = Duration(hours: 1);

/// Prazo da pergunta ao servidor: um RPC pendurado não pode segurar o vigia.
const _prazoDaConsulta = Duration(seconds: 10);

/// Ajustes que vêm do ambiente (só o ensaio do CI muda os padrões).
@immutable
class AjustesDoVigia {
  const AjustesDoVigia({
    this.intervalo = kIntervaloDoVigia,
    this.lembrete = kIntervaloDoLembrete,
    this.aplicarSemPerguntar = false,
  });

  final Duration intervalo;
  final Duration lembrete;

  /// `true` aplica assim que baixa, sem o aviso. Ver `kPoliticaEnv`.
  final bool aplicarSemPerguntar;
}

/// Onde está a atualização que o vigia encontrou.
enum EstadoDaAtualizacao {
  /// Nada a fazer (ou nada encontrado ainda).
  ocioso,

  /// Versão nova encontrada; o pacote está descendo em segundo plano.
  baixando,

  /// Pacote baixado, esperando a pessoa mandar atualizar.
  pronta,

  /// "Atualizar agora" clicado com um envio em curso: aplica quando terminar.
  aguardandoEnvios,

  /// Aplicando e reiniciando. Se der certo, o processo sai durante este
  /// estado.
  aplicando,
}

/// Pergunta ao servidor a última versão publicada no canal do app.
/// `null` = não deu para saber (ver `consultarVersaoPublicada`).
typedef ConsultaDeVersao = Future<String?> Function();

/// Faz o app aberto saber que há versão nova, sem precisar ser reaberto.
///
/// A cada [AjustesDoVigia.intervalo] (com um sorteio de ±10% para mil apps
/// abertos não perguntarem no mesmo segundo):
/// 1. pergunta ao servidor a última versão publicada (RPC leve, com cache);
/// 2. se ela difere da versão deste binário e ainda não foi tratada, pede ao
///    Velopack para conferir o feed e baixar em segundo plano — quem decide se
///    é mesmo mais nova é o Velopack, então uma versão velha no servidor nunca
///    vira downgrade;
/// 3. sem resposta do servidor, a cada [kTiquesAteConsultarOFeed] tiques
///    pergunta direto ao feed (reserva para sem sessão ou servidor sem o
///    campo).
///
/// Baixou: mostra o aviso "Atualizar agora / Depois". O app nunca reinicia sem
/// a pessoa pedir, nem oculto na bandeja. "Depois" troca o aviso por um botão
/// fixo, e o aviso volta a cada [AjustesDoVigia.lembrete] enquanto a versão não
/// for instalada. Se o app for fechado pelo "Sair", ela entra na próxima
/// abertura (o Velopack aplica o pacote pendente ao abrir).
///
/// "Atualizar agora" com um envio em curso espera ele terminar: reiniciar no
/// meio perderia o anexo.
///
/// O timer é reagendado a cada tique, então a suspensão do Windows não
/// acumula disparos: na retomada vem um tique só.
class VigiaDeVersao extends ChangeNotifier {
  VigiaDeVersao({
    required this._checker,
    required this._consultarVersao,
    required String versaoLocal,
    this._ajustes = const AjustesDoVigia(),
    this._tiquesAteConsultarOFeed = kTiquesAteConsultarOFeed,
    OperacoesEmCurso? operacoes,
    Random? sorteio,
  }) : _versaoLocal = versaoLocal.trim(),
       _operacoes = operacoes ?? OperacoesEmCurso.instancia,
       _sorteio = sorteio ?? Random();

  final UpdateChecker _checker;
  final ConsultaDeVersao _consultarVersao;
  final String _versaoLocal;
  final AjustesDoVigia _ajustes;
  final int _tiquesAteConsultarOFeed;
  final OperacoesEmCurso _operacoes;
  final Random _sorteio;

  EstadoDaAtualizacao _estado = EstadoDaAtualizacao.ocioso;
  String? _versaoPronta;
  bool _adiada = false;
  bool _falhouAoAplicar = false;
  bool _parado = false;
  Timer? _timer;
  Timer? _lembrete;

  /// A rodada em andamento. "Atualizar agora" espera por ela: as duas usam o
  /// Velopack, que faz uma operação por vez.
  Future<void>? _rodadaAtual;

  /// Última versão anunciada pelo servidor que já passou pelo Velopack: não
  /// pergunta de novo ao feed pela mesma versão.
  String? _ultimaTratada;
  int _tiquesSemServidor = 0;
  int _falhasSeguidas = 0;
  int _tiquesDeEspera = 0;

  EstadoDaAtualizacao get estado => _estado;

  /// A versão que está pronta (a anunciada pelo servidor ou, pela consulta
  /// direta ao feed, a que o Velopack baixou).
  String? get versaoPronta => _versaoPronta;

  /// O aviso aparece com o pacote pronto (salvo depois de "Depois") e enquanto
  /// a atualização pedida não termina.
  bool get avisoVisivel => switch (_estado) {
    EstadoDaAtualizacao.pronta => !_adiada,
    EstadoDaAtualizacao.aguardandoEnvios ||
    EstadoDaAtualizacao.aplicando => true,
    EstadoDaAtualizacao.ocioso || EstadoDaAtualizacao.baixando => false,
  };

  /// Depois de "Depois", o botão fixo fica no lugar do aviso.
  bool get botaoVisivel => _estado == EstadoDaAtualizacao.pronta && _adiada;

  /// A última tentativa de instalar falhou; o aviso diz isso e deixa repetir.
  bool get falhouAoAplicar => _falhouAoAplicar;

  /// Começa a vigiar. O primeiro tique vem depois de um intervalo: a checagem
  /// da abertura acabou de rodar.
  void iniciar() {
    if (_parado || _timer != null) return;
    _agendar();
  }

  void _agendar() {
    if (_parado) return;
    final base = _ajustes.intervalo.inMilliseconds;
    final variacao = (base * 0.1 * (_sorteio.nextDouble() * 2 - 1)).round();
    _timer = Timer(Duration(milliseconds: base + variacao), () async {
      await tique();
      _agendar();
    });
  }

  /// Uma rodada do vigia. Pública para os testes; o timer chama sozinho.
  @visibleForTesting
  Future<void> tique() async {
    if (_rodadaAtual != null || _parado) return;
    final rodada = _rodadaSegura();
    _rodadaAtual = rodada;
    await rodada;
    _rodadaAtual = null;
  }

  Future<void> _rodadaSegura() async {
    try {
      await _rodada();
    } catch (e) {
      // Nada aqui pode derrubar o app: o próximo tique tenta de novo.
      _log('rodada do vigia falhou: $e');
    }
  }

  /// Com o pacote pronto o vigia segue procurando: se sair outra versão antes
  /// de a pessoa atualizar, é ela que será instalada.
  bool get _podeProcurar =>
      _estado == EstadoDaAtualizacao.ocioso ||
      _estado == EstadoDaAtualizacao.pronta;

  Future<void> _rodada() async {
    if (!_podeProcurar) return;
    if (_estado == EstadoDaAtualizacao.pronta && _ajustes.aplicarSemPerguntar) {
      await _aplicar();
      return;
    }

    if (_tiquesDeEspera > 0) {
      _tiquesDeEspera--;
      return;
    }

    String? publicada;
    try {
      publicada = await _consultarVersao().timeout(_prazoDaConsulta);
    } catch (_) {
      publicada = null;
    }
    // A pessoa pode ter clicado em "Atualizar agora" durante a consulta.
    if (_parado || !_podeProcurar) return;
    publicada = publicada?.trim();
    if (publicada != null && publicada.isEmpty) publicada = null;

    if (publicada != null) {
      _tiquesSemServidor = 0;
      if (publicada == _versaoLocal || publicada == _ultimaTratada) return;
      _log('servidor anuncia a versão $publicada (esta é $_versaoLocal)');
    } else {
      _tiquesSemServidor++;
      if (_tiquesSemServidor < _tiquesAteConsultarOFeed) return;
      _tiquesSemServidor = 0;
      _log('servidor sem resposta de versão; consultando o feed direto');
    }

    // Já havendo uma versão pronta, o download novo é silencioso: o aviso (ou
    // o botão) que está na tela continua valendo.
    final jaHaviaPronta = _estado == EstadoDaAtualizacao.pronta;
    if (!jaHaviaPronta) _mudar(EstadoDaAtualizacao.baixando);
    final resultado = await _checker.baixarSeHouver();
    switch (resultado) {
      case ResultadoAtualizacao.baixada:
        _falhasSeguidas = 0;
        _ultimaTratada = publicada;
        final versao = publicada ?? _checker.versaoBaixada;
        final mudou = versao != _versaoPronta;
        _versaoPronta = versao;
        if (jaHaviaPronta) {
          if (mudou) _notificar();
          return;
        }
        _adiada = false;
        _falhouAoAplicar = false;
        _mudar(EstadoDaAtualizacao.pronta);
        if (_ajustes.aplicarSemPerguntar) await _aplicar();
        return;
      case ResultadoAtualizacao.emDia:
        // O servidor anunciou algo que o Velopack não considera mais novo
        // (republicação, versão igual com outro nome): não insiste nela.
        _falhasSeguidas = 0;
        _ultimaTratada = publicada;
      case ResultadoAtualizacao.falhou:
        _esperarDepoisDeFalha();
      case ResultadoAtualizacao.ignorado:
      case ResultadoAtualizacao.naoInstalado:
      case ResultadoAtualizacao.atualizando:
      case ResultadoAtualizacao.emAndamento:
        break;
    }
    if (!jaHaviaPronta) _mudar(EstadoDaAtualizacao.ocioso);
  }

  /// "Atualizar agora", do aviso ou do botão fixo: instala e reinicia. Com um
  /// envio em curso, espera terminar; até lá, [depois] desiste.
  Future<void> atualizarAgora() async {
    if (_estado != EstadoDaAtualizacao.pronta) return;
    _lembrete?.cancel();
    _adiada = false;
    _falhouAoAplicar = false;
    if (!_operacoes.livre) {
      _mudar(EstadoDaAtualizacao.aguardandoEnvios);
      await _operacoes.aguardarLivre();
      if (_parado || _estado != EstadoDaAtualizacao.aguardandoEnvios) return;
    }
    _mudar(EstadoDaAtualizacao.aplicando);
    await _rodadaAtual;
    await _aplicar();
  }

  /// "Depois": o aviso dá lugar ao botão fixo e volta em
  /// [AjustesDoVigia.lembrete].
  void depois() {
    if (!avisoVisivel || _estado == EstadoDaAtualizacao.aplicando) return;
    _estado = EstadoDaAtualizacao.pronta;
    _adiada = true;
    _falhouAoAplicar = false;
    _lembrete?.cancel();
    _lembrete = Timer(_ajustes.lembrete, () {
      if (!botaoVisivel) return;
      _adiada = false;
      _notificar();
    });
    _notificar();
  }

  Future<void> _aplicar() async {
    _mudar(EstadoDaAtualizacao.aplicando);
    final resultado = await _checker.aplicar();
    // Voltar daqui é sinal de que o processo não saiu.
    _log('a versão nova não foi aplicada ($resultado); o app segue aberto');
    if (resultado == ResultadoAtualizacao.atualizando) {
      // O feed não tem mais a versão: não há o que oferecer. Recomeça.
      _versaoPronta = null;
      _ultimaTratada = null;
      _esperarDepoisDeFalha();
      _mudar(EstadoDaAtualizacao.ocioso);
      return;
    }
    // Sem rede, por exemplo. O pacote segue baixado: a pessoa tenta de novo.
    _falhouAoAplicar = true;
    _mudar(EstadoDaAtualizacao.pronta);
  }

  void _esperarDepoisDeFalha() {
    _falhasSeguidas++;
    _tiquesDeEspera = min(1 << min(_falhasSeguidas - 1, 4), kTetoDaEspera);
  }

  void _mudar(EstadoDaAtualizacao novo) {
    if (_estado == novo) return;
    _estado = novo;
    _notificar();
  }

  void _notificar() {
    if (!_parado) notifyListeners();
  }

  @override
  void dispose() {
    _parado = true;
    _timer?.cancel();
    _lembrete?.cancel();
    super.dispose();
  }

  static void _log(String msg) =>
      developer.log(msg, name: 'smart_core_tenant.update');
}

/// O canal do feed do Velopack (`…/feed/beta` → `beta`). Vazio quando a URL
/// não termina num canal conhecido.
String canalDoFeed(String feedUrl) {
  final segmentos = Uri.tryParse(
    feedUrl.trim(),
  )?.pathSegments.where((s) => s.isNotEmpty).toList();
  final ultimo = (segmentos == null || segmentos.isEmpty) ? '' : segmentos.last;
  return (ultimo == 'beta' || ultimo == 'stable') ? ultimo : '';
}
