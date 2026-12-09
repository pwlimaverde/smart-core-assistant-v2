import 'package:api_client/api_client.dart';
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/model/session.dart';
import '../../domain/parameters/refresh_parameters.dart';
import '../jwt_payload.dart';

/// Datasource gRPC-Web do refresh: só I/O. Chama `AuthService.Refresh` e mapeia
/// o par rotacionado (access + refresh novos) para [Session].
final class RefreshGrpcDatasource
    implements Datasource<Session, RefreshParameters> {
  final AuthServiceClient _client;

  const RefreshGrpcDatasource({required this._client});

  /// Prazo da chamada, como deadline do gRPC e não `Future.timeout`.
  ///
  /// A diferença é o que acontece com o pedido ao estourar: o `Future.timeout`
  /// só parava de esperar — a chamada seguia e podia chegar ao servidor depois,
  /// que rotacionava o refresh sem ninguém guardar o novo. A tentativa seguinte
  /// mandava o antigo e o servidor revogava a sessão inteira por reuso. Com o
  /// deadline a chamada é cancelada e o servidor recebe o prazo junto.
  static const _prazo = Duration(seconds: 10);

  @override
  Future<Session> call(RefreshParameters parameters) async {
    final resp = await _client.refresh(
      RefreshRequest(refreshToken: parameters.refreshToken),
      options: CallOptions(timeout: _prazo),
    );
    return JwtPayload.decode(resp.accessToken).paraSession(
      accessToken: resp.accessToken,
      refreshToken: resp.refreshToken,
    );
  }
}
